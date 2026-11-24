# Stage telemetry in Factory Office — docs-first plan

**Status:** proposal for review. Not an implementation, not acceptance, not a
contract freeze.
**Date:** 2026-11-24
**Base commit:** `12f420936224c3553745020e9d6385007b499d98` (branch
`factory/telemetry-office-plan-20261124`).
**Decision mechanism:** `DETERMINISTIC`. Stage, timing, usage coverage, error
class and unknown state are projections of durable Core records and events. No
model decides what is displayed, and no model output grants authority.
**Companions:** [consumer contract request](stage-telemetry-office-contract-request.md),
[deterministic fixture plan](stage-telemetry-office-fixtures.md) and
[DTO codegen backlog](stage-telemetry-dto-codegen-backlog.md).

## 1. User job and boundary

The operator supervising one Campaign must be able to answer, without raw API
calls or a terminal:

- Which stage is running now, which finished, which is waiting, and for how long
  (observed, not inferred)?
- Did it fail? What typed cause, was it retried, what recovery was recorded, and
  who owns the next step?
- Which exact candidate/evidence and how many model calls/tokens are attached to
  this Campaign, and which numbers are `UNKNOWN` or `PARTIAL`?
- Is the view live, stale, disconnected, truncated or unauthorized?

This slice is **read-only observability**. It adds no authorization, retry,
repair, delivery or gate operation. A displayed recovery is a recorded fact; any
button that changes state must invoke an existing Core operation and is out of
scope here.

Non-goals: a new generic telemetry dashboard, a new top-level navigation item, a
second event store, raw prompts/outputs/source bodies, invented timestamps,
invented zero usage, or `ACCEPTED` without an exact candidate Gate record.

## 2. Surfaces that already exist (real code)

| Surface | Where | What it provides today | Limit for this job |
|---|---|---|---|
| Campaign detail | `office/src/views/CampaignDetail.tsx` (`/campaigns/:campaignId`) | Objective header, pulse, tabs Overview / WorkGraph / Execution / Candidates / Evidence / Gate / Budget / Events (`TABS` L512–546); 5 s poll; `?tab=` and `?unit=` are URL-backed | Overview "workflow" rows are labels derived from action/task/run counts, with no start/finish/duration (`L400–510`). Execution tab lists runs and attempts with status and `created_at` only (`L832–982`), with no run/attempt links and no attempt→session grouping. Branch `campaignDetail.error.stale` only covers refresh failure. |
| Campaign projection | `native/src/bin/core.rs` `campaign_detail_projection` (L8428–8556) | `campaign`, `authorization`, `environment`, `inference`, `tasks`, `runs`, `attempts`, `candidates`, related `events`, `linked_issues` | No stage/timing/error/model-call projection. Events are the raw durable page, not an interpreted stage view. **Office `CampaignDetail` DTO omits the `inference` field** (`office/src/coreApi.ts` L1197–1207), so inference envelope/spending status is unreachable today. |
| Run / Attempt DTO | `office/src/coreApi.ts` L290–302; `native/src/db/mod.rs` L259–272; `migrations/0001_initial.sql` L41–58 | `id`, parent id, `status`, `created_at` | No `started_at`, `finished_at`, duration, failure code, retry/recovery fields. Any duration must come from a Core projection or be labelled derived; the current schema has no extra timing column. |
| Request workflow trace | `office/src/views/RequestTrace.tsx`; `GET /agentic/requests/{id}/trace`; `native/src/trace.rs` | Bounded newest page, replayed state, step rows, alerts, redacted event log, refresh/offline handling; core never invents missing state | Request-scoped only (`/requests/:requestId`); its state is the planning/intake pipeline, not Campaign execution. `TraceStepView` has `createdAt`/`updatedAt`, `attempt`, `open`, `lastSequence` but no explicit start/finish or duration summary. Not shown on Campaign detail. |
| Durable steps | `native/src/workflow.rs` `WorkflowStepRecord` L389–403 | `kind`, `status`, `attempt`, hashes, `created_at`, `updated_at` | Detail is not exposed; no error taxonomy or wait reason. |
| Provider sessions + usage | `office/src/components/office/ParticipantSessionList.tsx`; `ProviderSession` DTO `office/src/coreApi.ts` L309–331 | State, provider/model, tokens, cost, `usage_known`, cleanup, `error` (free text), timestamps | Available on Campaign Budget/Execution through sessions; no per-stage attribution; `error` is untyped. |
| Global model calls | `GET /model/calls?limit`; `office/src/views/Runtime.tsx`; `ModelCallRecord` `office/src/coreApi.ts` L1304 | Reservation id, role, provider/model, tokens, cost, `usage_known`, state, error, timestamps; unresolved calls | `limit` only (handler L9802–9812). No Campaign filter. Record has `objective_id`/`scope_id` but no `campaign_id`. Runtime is global, not Campaign drilldown. |
| Events tab | `CampaignDetail.tsx` Events tab (L1409–1504); `GET /events` | Durable correlated events with sequence; Core supports `after`/`limit` cursor | Office renders the embedded, unbounded reversed list; it does not use the `/events` cursor, has no kind filter or stage grouping. |
| Runtime observability | `/runtime`; `GET /observability`; `ObservabilityStatus` L1327 | Exporter cursor/exported/dropped/failed/pending/last error | Telemetry-export health, not Campaign stage state. |
| Agent inspector | `/agents/:participantId`; `ParticipantInspector.tsx` | Per-participant usage, provenance, failure reason, tool events | Participant-scoped; no Campaign stage timeline. Link target for drilldown. |

Normative context: `docs/product/office-ui-standard.md` §6.2 (Campaign tabs and
pulse), §7 (Badge/Status, Timeline, Empty/Error/Offline, Drawer), §8 (truthful
state), §9 (a11y); `docs/observability/telemetry.md` L33 (stage duration/errors,
wait/recovery, retry rate, `KNOWN/PARTIAL/UNKNOWN` usage), L35 (usage is
telemetry, not a cap), L73 (redaction), L85 (unreported usage stays unknown).

## 3. Core → Office impact matrix

Status values: `EXISTS` (Core + Office), `CORE_ONLY`, `MISSING`.

| # | Capability | Core today | Office today | Gap / decision | Status |
|---|---|---|---|---|---|
| T1 | Current Campaign stage | **No Campaign/Run/Attempt stage enum exists.** `WorkflowState`/`WorkflowStepStatus` model the agentic planning pipeline; `IntakeState` models request intake; ordered `run.status_changed`/`workflow.step.*` events are durable | Campaign Overview shows a static label list; RequestTrace shows request workflow state and steps only on the request route | Need a **new** Campaign-scoped stage projection (phase, status, run/step identity, `open`, last sequence); do not reuse `WorkflowState` as if it were Campaign execution. No invented "current" when no run exists | MISSING |
| T2 | Stage start/finish/duration | `WorkflowStepRecord.created_at/updated_at`; the trace payload allowlist recognizes `durationMs`, but no guarantee a duration is recorded; campaign/run/attempt rows have only `created_at` | RequestTrace shows `updatedAt` only | Need explicit `startedAt`, `finishedAt`, `observedDurationMs` and a `timingBasis` enum; `null` + reason when not recorded. Do not derive duration from `updated_at` and call it execution time | MISSING |
| T3 | Waiting time | Event order only; progress supervision (`stagnant_checkpoints`, `unsuccessful_replans`, `progress_holds`) is persisted but has **no HTTP route** | None | Need `waitingMs` only with a recorded `waitKind` (`QUEUE`, `WORKER_LEASE`, `OWNER_APPROVAL`, `RETRY_BACKOFF`, `UNKNOWN`); never label idle time as thinking. If Core cannot expose hold reasons, omit the wait instead of guessing | MISSING |
| T4 | Typed error cause | Rich typed errors exist in **specific domains** (delivery `{kind,code,retryable,blockers}`, issue delivery, GitHub, candidate diff, model gateway), but `api_error` is flat `{error}` (plus a few codes) and run failure is free text in `run.status_changed` detail | Error strings in session list/inspector; repair banner on Gate | Need Campaign-scoped `{code, class, retryable, attempt, recoveryRef}`; stable codes; reuse domain codes where they exist; no free-form reason as the primary key | MISSING |
| T5 | Retry / recovery | Repair authorization, retry counters in specific subsystems | Repair UI exists for Campaign; no unified per-stage display | Display recorded attempt index, retry count and recovery decision; do not add a retry button unless Core exposes the exact operation | CORE_ONLY, fragmented |
| T6 | Exact candidate/evidence | Candidate sha/tree/spec, receipts, Gate endpoints already used by Campaign | Candidates/Evidence/Gate tabs exist | Stage row should reference candidate/receipt ids only; no evidence body duplication | EXISTS |
| T7 | Model calls per Campaign | Global ledger with role/provider/model/tokens/cost/usage; `/lead/requests/{id}` already includes that request's `model_calls` and `spending`; `/office/overview` samples the latest 200 calls | Global `/runtime` model-call table; Campaign Budget shows **Lead reservations only** (`CampaignDetail.tsx` L1320–1404) | Need Campaign/run/attempt attribution or a Campaign filter; count calls and show usage coverage. Do not present the 200-call global sample as a Campaign total | MISSING (attribution) |
| T8 | Usage coverage | `usage_known` on sessions and model calls | Session table and inspector show measured/unknown | Need stage/Campaign rollup with `KNOWN/PARTIAL/UNKNOWN`; never sum unknown as zero | CORE_ONLY |
| T9 | Unknown/stale/disconnected/truncated | Trace alerts/bounds and redacted payloads exist for requests; campaign detail loads **all** related events then filters, with raw `detail` strings and no bound | RequestTrace handles stale/offline/truncated; Campaign detail polls every 5 s and only shows a load error | Need an explicit coverage banner on the Campaign stage panel: missing events, truncation, refresh failure, last loaded time. The new read must be redacted and bounded; do not reuse raw campaign event `detail` | CORE_ONLY (request only) |
| T10 | Deep links without duplicate navigation | Existing tabs are URL-backed (`?tab=`), `/runs` and `/workers` are intentional redirects | Tabs and `?unit=` are URL-backed; no run/attempt selection | Add `?tab=execution&stage=<id>` (and optional run/attempt) plus links to Events, request trace and Agent Office; do not revive `/runs` or add a tab | EXISTS (extension needed) |
| T11 | Campaign inference/spend ceiling | `campaign_detail_projection` returns `inference` (envelope + spending status); Office DTO omits it | Unreachable in Office | Adjacent, not required for stage telemetry. Only include if the frozen contract exposes it; do not build a second spend surface | CORE_ONLY |

Operational constraints found in the audits: views use hand-written
`useState`/`useEffect` + `setInterval` polling (Campaign 5 s, Runtime 5 s,
AgentOffice 5 s, Campaigns 6 s, RequestTrace 10 s) with no react-query/Redux and
no SSE; only `RequestTrace` separates a background refresh failure into an
offline callout. The Campaign Events tab is an unbounded reversed list, and
Office does not use the Core `/events` cursor. Campaign detail loads all related
events and filters in Core rather than paging. Any new panel must follow the
same polling/`alive` guard pattern and must not add an unbounded client-side
join.

Serialization: most DB records (`Campaign`, `Run`, `Attempt`, `Event`,
`Candidate`, `Gate`, `ModelCallRecord`, `ProviderSession`) serialize
**snake_case** because they have no `rename_all`; trace, participant, inference
and delivery projections use **camelCase**. Any new DTO must state its casing
explicitly and the Office client must not guess between `run_id` and `runId`.

Parity anchors: `CAP-050` Campaign operational workspace, `CAP-051` Runtime
operational console, `CAP-012` Durable events and telemetry. `CAP-066` (Agent
fleet observability and cost) is proposed in `capabilities.yaml` but absent from
`office-parity.json`; this slice should extend CAP-050/CAP-051 rather than
invent a new capability row, unless the Core contract is Campaign-independent.

## 4. Consumer contract (required before UI code)

**Core contract frozen for Office consumption:** `7421df31c00b2d881f82b3bcd4cccff6f5e4220e`
(`CampaignStageTelemetry`, schemaVersion 1, camelCase). The route is written in
the isolated Core branch; the exact consumer fields, nullability, bounds and
uniqueness/range checks are mirrored in the generated
`office/src/generated/stageTelemetry.ts` and the boundary validator
`office/src/stageTelemetryValidation.ts`.
Core review 70 still tracks B1 (timing under truncation) and B2 (Run
`finishedAt` when a later stage is non-terminal); the fix must not change the
DTO shape. See the [contract request annex](stage-telemetry-office-contract-request.md).

**Transport decided by Root (2026-11-24):** `GET /campaigns/{id}/telemetry`,
read-only, on the Office-access router with Campaign authorization, camelCase
`schemaVersion: 1`, response `CampaignStageTelemetry` from Core slice `782`.
`ledgerSequence` controls staleness. The exact frozen DTO is
`7421df31c00b2d881f82b3bcd4cccff6f5e4220e`; the Office mirror is generated in
`office/src/generated/stageTelemetry.ts` and the boundary parser is
`office/src/stageTelemetryValidation.ts`. The panel is mounted in
Execution and its usage table in Budget; a 404 renders an explicit unavailable
state and stops polling until the route lands in the integrated baseline.

```text
StageTelemetry
  campaignId: string
  generatedAt: RFC3339
  coverage: COMPLETE | PARTIAL | UNKNOWN
  coverageReasons: [EVENTS_TRUNCATED | STEPS_TRUNCATED | REPLAY_REJECTED |
                    USAGE_UNMEASURED | MISSING_TIMING | NO_DURABLE_RUN |
                    SOURCE_UNAVAILABLE]
  run: { id, state, revision, planSha256, createdAt, updatedAt } | null
  stages: [Stage]
  usage: UsageRollup
  links: { requestId?, eventsTab, participantIds[] }

Stage
  stageId: string                  // stable derived id, not a new authority
  stepKind: string | null          // recorded WorkflowStepRecord.kind
  phase: string                    // NEW Campaign stage code; vocabulary pending
  status: PENDING | RUNNING | SUCCEEDED | FAILED | BLOCKED | SKIPPED | UNKNOWN
  attempt: number
  runId: string | null
  open: boolean
  startedAt: RFC3339 | null
  finishedAt: RFC3339 | null
  observedDurationMs: number | null
  timingBasis: STEP_RECORD | EVENTS | EVENT_DURATION | UNKNOWN
  waitingMs: number | null
  waitKind: QUEUE | WORKER_LEASE | OWNER_APPROVAL | RETRY_BACKOFF | UNKNOWN | null
  lastSequence: number | null
  error: { code, class, retryable, attempt, recoveryRef } | null
  evidenceRefs: [{ kind, id, sha256? }]

UsageRollup
  calls: number
  measuredCalls: number
  inputTokens: number | null
  outputTokens: number | null
  totalTokens: number | null
  costMicros: number | null
  coverage: KNOWN | PARTIAL | UNKNOWN
  byRole: [{ role, calls, usage }]
```

Rules the contract must satisfy:

1. Nullable means not recorded; never coerce to `0` or "now".
2. `coverage` and every `usage` are first-class labels rendered next to the
   number.
3. No prompt, completion, source body, credential, authorization header or raw
   event payload. Only allowlisted enum codes, ids, numbers/booleans and hashes.
4. Bounded pages with an explicit truncation flag; a truncated read cannot be
   presented as complete.
5. Stage identity and status derive from durable records. A replay error is an
   alert, not a fabricated stage.
6. No model call, retry, repair or delivery authority is added.
7. The new read must be registered on the Office-access router
   (`native/src/bin/core.rs` `office_api_router`, L1147–1444), not only the full
   `api_router`; otherwise the browser cannot use it.
8. Casing is explicit per field. Do not mix the existing snake_case DB records
   with camelCase trace/participant projections in one DTO by accident.
9. The response is a dedicated redacted projection. Do not expose raw
   `events.detail`, `workflow_checkpoints.state_json`, `model_call_responses`,
   prompts or source bodies.
10. If Core cannot produce timing/wait/usage for a stage, return `null` plus a
    coverage reason; do not synthesize it from `created_at` or a global sample.

## 5. Office design

### 5.1 Placement

- **Primary:** extend the existing Campaign **Execution** tab with a read-only
  "Stage telemetry" panel above "Runs and attempts". This is where the operator
  already looks for execution; it avoids a new tab or route and keeps the
  Campaign pulse unchanged.
- **Usage:** extend the existing **Budget** tab with an "Observed model calls"
  section that consumes `UsageRollup`. Runtime stays the global ledger.
- **Drilldown:** expandable stage rows (`<details>` or a row with
  `aria-expanded`) that reveal cause, attempts, recovery ref, timing basis,
  model calls for that stage and links. Deep link: `?tab=execution&stage=<id>`
  (and optional `run`/`attempt`, mirroring the existing `?unit=` pattern). No
  drawer for this slice; a drawer would duplicate the existing tab navigation
  and adds focus-management cost without new data.
- **Run/attempt context:** select a recorded run or attempt inside Execution and
  narrow the stage list; do not revive `/runs` or `/workers` (they are
  intentional redirects, `App.tsx` L268–275) and do not add a run-detail route.
- **Links, not copies:** stage row → Events tab filtered/anchored by sequence;
  stage row → `/requests/:requestId` trace when a related request exists;
  stage row → `/agents/:participantId` when a participant is recorded. Do not
  re-render the full event log or participant inspector inside Campaign.
- **No new top-level navigation.** Sidebar "Activity & telemetry" remains the
  global console.

### 5.2 Composition

1. Panel header: "Stage telemetry", observed-at timestamp, refresh button,
   coverage badge (`COMPLETE`/`PARTIAL`/`UNKNOWN`), and a one-line explanation.
2. Coverage banner when `PARTIAL`/`UNKNOWN`: reason codes, last loaded time,
   retry refresh, and a link to the Events tab. Never a green success state.
3. Stage list: phase/step, status badge, attempt, started/finished (localized),
   duration, wait + wait kind, error code badge, recovery reference. Missing
   values render `Unknown` with a reason tooltip, not `0`.
4. Expanded row: typed error class/retryable, recorded recovery decision (text
   from a stable code, not free-form model prose), evidence refs, per-stage
   usage, links.
5. Empty: no durable run/stage yet — explain that telemetry begins after a run
   is recorded; link to the Campaign pulse/Plan; no fake stages.
6. Error/offline: last successful data stays visible with `STALE`; explicit
   "last loaded" and retry; a disconnected view never means the agent stopped.
7. Unauthorized/expired: safe recovery message; no partial data leak.

Reuse `Panel`, `Badge`, `StatusBadge`, `Button`, `EmptyState`, `ErrorState`,
`LoadingState`, `Tabs` and the existing table/`table-responsive` markup. Do not
introduce a new `DataTable`, `Timeline` or `Drawer` primitive for this slice
(none exists today). If a timeline is needed, render it as a semantic ordered
list inside the panel. Cost must use the existing `formatMicros`; do not print
raw micros. Any `UNMEASURED`/`NOT RECORDED` literal touched by the new panel must
use localized keys rather than the hardcoded English used in some existing
inspector branches.

### 5.3 Truth rules

- `ACCEPTED` remains Gate-owned; stage telemetry never renders it as a stage
  result.
- `RUNNING`/`PENDING` are recorded statuses, not inferred from time elapsed.
- Duration and wait are observed telemetry; they are never productivity caps or
  SLA promises.
- `UNKNOWN`/`PARTIAL` are always visible next to the value they qualify.
- No button that lacks an authenticated Core operation. Refresh is a read.

## 6. Per-option acceptance matrix (planned, not executed)

Every row is `NOT_TESTED` at this docs-only base. Evidence will be a
candidate-bound browser manifest for the future UI slice; component tests are
development support, not product acceptance.

| ID | Surface / control | Expected result | Evidence | Result |
|---|---|---|---|---|
| UI-001 | Execution tab, panel load | Covered skeleton with accessible name; no layout shift into other tabs | browser manifest | NOT_TESTED |
| UI-002 | Empty (no durable run) | Explanatory empty state, no invented stages, link to Plan/pulse | browser manifest | NOT_TESTED |
| UI-003 | Ready, complete coverage | Stage rows in recorded order; status badges; timestamps localized; coverage `COMPLETE` | browser manifest | NOT_TESTED |
| UI-004 | Partial/truncated coverage | `PARTIAL` badge + reason codes + Events link; no green summary | browser manifest | NOT_TESTED |
| UI-005 | Unknown timing | `Unknown` for start/finish/duration with reason; no `0 ms` | browser manifest | NOT_TESTED |
| UI-006 | Failed stage with typed error | Error code/class badge, attempt, retryable label; no raw stack/prompt | browser manifest | NOT_TESTED |
| UI-007 | Recovery recorded | Recovery reference/decision displayed as fact; no action button unless a Core operation exists | browser manifest | NOT_TESTED |
| UI-008 | Usage known | Calls/tokens/cost with `KNOWN`; per-role breakdown; tabular numerals | browser manifest | NOT_TESTED |
| UI-009 | Usage partial/unknown | `PARTIAL`/`UNKNOWN` next to counts; unknown calls not summed as zero | browser manifest | NOT_TESTED |
| UI-010 | Expand/collapse stage | `aria-expanded`, keyboard Enter/Space, focus stays on trigger, content reachable | browser manifest | NOT_TESTED |
| UI-011 | Link to Events | Switches to Events tab and preserves Campaign; anchor/sequence is truthful | browser manifest | NOT_TESTED |
| UI-012 | Link to request trace | Navigates to existing `/requests/:id` trace; trace owns its own states | browser manifest | NOT_TESTED |
| UI-013 | Link to participant | Navigates to existing `/agents/:participantId`; no duplicated inspector | browser manifest | NOT_TESTED |
| UI-014 | Refresh | Busy state, no double submit, last loaded updates only on success | browser manifest | NOT_TESTED |
| UI-015 | Stale/offline poll failure | Last data stays, `STALE`/offline callout, retry, `aria-live` announcement | browser manifest | NOT_TESTED |
| UI-016 | Unauthorized/expired | Safe recovery; no data leak; no false retry loop | browser manifest | NOT_TESTED |
| UI-017 | URL state | `?tab=execution&stage=...` restores after reload/back/forward; invalid id falls back safely | browser manifest | NOT_TESTED |
| UI-018 | Keyboard/focus | Tab order, visible focus, no focus trap without a dialog, skip link intact | manual + axe | NOT_TESTED |
| UI-019 | Responsive 1440/834/390 | Stage rows become readable cards/list; no horizontal overflow; touch targets ≥44 px for primary | screenshots + overflow check | NOT_TESTED |
| UI-020 | EN/ES | Every new string localized in both catalogs; no untranslated code leaking as prose | i18n parity test | NOT_TESTED |
| UI-021 | Console/network | No console errors, failed requests, 404s or duplicate polling storms | browser manifest | NOT_TESTED |
| UI-022 | Run/attempt selection | `?run=`/`?attempt=` narrows the stage list; back/forward/reload restore; invalid ids fall back to the full list with a truthful note | browser manifest | NOT_TESTED |
| UI-023 | Usage formatting | Cost uses `formatMicros`; `UNMEASURED`/unknown labels are localized in EN and ES; no hardcoded English leaks into ES | component + browser manifest | NOT_TESTED |

## 7. Responsive and accessibility requirements

- 1440: panel and expanded content use the existing content width; no sticky
  collision with Campaign pulse.
- 834: one-column Execution; stage facts wrap; links remain visible.
- 390: stage row becomes a stacked definition list; no clipped status/error;
  expand/collapse target full-width; no horizontal scroll inside the panel.
- WCAG 2.2 AA: semantic section heading, one `h1` per page (owned by
  `PageHeader`), status not color-only, `aria-live="polite"` for refresh/coverage
  changes, `aria-expanded` on disclosures, visible `:focus-visible`, reduced
  motion respected, 44 px primary targets, contrast verified in both themes.
- Screen-reader names: "Stage telemetry", "Refresh stage telemetry", "Show
  details for <stage>", "Coverage: Partial".

## 8. Verification plan for the future UI slice

1. Component tests for every matrix state using a typed fixture matching the
   frozen contract; mocks are development-only and never acceptance. The
   current `CampaignDetail.test.tsx` has no Execution-tab, Evidence, Events or
   stale-polling coverage, so the UI slice must add it rather than assume it.
2. Playwright against the real Compose stack: one Campaign with a complete run,
   one with missing timing, one failed stage, one unknown usage, one truncated
   events page, one offline refresh. Screenshots at 1440/834/390.
3. Axe scan plus manual keyboard/focus pass; no console errors/failed
   requests/404s.
4. Negative evidence: assert no `ACCEPTED`, no `0` for unknown, no prompt/source
   text, no fake "retrying" animation.
5. Update `office-parity.json` (CAP-050/CAP-051 extension or a justified new
   row), `capabilities.yaml` references and roadmap status in the same delivery.
6. Independent verifier exercises the journey against the frozen candidate;
   this plan does not claim any of it.

## 9. Proposed Action

| Field | Value |
|---|---|
| Working title | Stage telemetry in Campaign Execution (Office) |
| Base | `12f420936224c3553745020e9d6385007b499d98` + frozen Core telemetry commit |
| Risk | **R1** — read-only Office observability, new visible surface, depends on a Core projection; no authorization, spending, schema, credential or delivery change. Reassess from the actual diff. |
| Allowed paths (UI slice) | `office/src/views/CampaignDetail.tsx`, `office/src/components/office/StageTelemetry.tsx` (new), `office/src/coreApi.ts`, `office/src/i18n/catalog.en.ts`, `office/src/i18n/catalog.es.ts`, `office/src/styles/views.css`, `office/src/views/CampaignDetail.test.tsx`, `office/src/components/office/StageTelemetry.test.tsx` (new), `office/e2e-browser/stage-telemetry.mjs` (new), `docs/implementation/stage-telemetry-office-plan.md`, `docs/implementation/stage-telemetry-office-contract-request.md`, `docs/implementation/stage-telemetry-office-fixtures.md`, `docs/product/office-parity.json`, `docs/product/capabilities.yaml`, `docs/roadmap/ROADMAP.md`, `docs/evidence/<slice>-<date>/` |
| Dependencies | (1) Core telemetry projection frozen by the Core owner and confirmed through Root; (2) exact contract fields/nulls/bounds/casing; (3) route registered on `office_api_router`, not only `api_router`; (4) fixture data for the matrix states; (5) no new endpoint invented by Office |
| Deliverables | Plan (this file), contract and fixture annexes, UI slice, component + browser tests, parity/registry updates, candidate-bound evidence manifest |
| Acceptance | Matrix UI-001…UI-023 with real browser evidence at 1440/834/390, axe/keyboard pass, no false green/unknown-as-zero, independent verification |
| Budget | No paid inference, no Factory model calls, no browser/stack execution in this docs-only slice |

**Complementary P1 (not a dependency):** the new DTO is a pilot for
Rust→TypeScript generation (`ts-rs` preferred, `schemars` fallback) with a drift
test, limited to `StageTelemetry`. It must not rewrite `coreApi.ts` or all routes
and must not delay the first UI slice. See the
[DTO codegen backlog](stage-telemetry-dto-codegen-backlog.md).

## 10. Risks and open decisions

1. **Core fix pending after freeze.** Transport and DTO shape are settled
   (`GET /campaigns/{id}/telemetry`, Option B, `7421df31`), including the B1/B2
   timing repair with no DTO shape change. Core exact checks/review remain
   pending; the Office consumer is adapted, boundary-validated and mounted with
   an honest unavailable state, but must not claim browser acceptance until the
   route lands in the integrated baseline.
2. **No Campaign stage vocabulary.** `WorkflowState` is planning-only and
   `IntakeState` is request intake; neither is a Campaign/Run/Attempt stage. The
   contract must add and name the stage vocabulary before UI work; the UI must
   not relabel an existing enum as an execution stage.
3. **Timing basis.** `created_at` may be record insertion, not execution start.
   Core must name the basis; otherwise render `UNKNOWN`.
4. **Wait semantics.** "Waiting" can mean queue, lease, owner approval or retry
   backoff. Mislabeling idle time as model thinking is a truth failure.
5. **Model-call attribution.** Without Campaign/run/attempt linkage, the UI must
   not present the global ledger as Campaign usage.
6. **Failure taxonomy.** Free-text `error`/`failure_reason` cannot power a
   stable badge or retry label. A typed code set is required.
7. **Parity ownership.** CAP-066 exists in the registry but not the parity
   matrix; decide extension versus new row before the UI PR.
8. **Status words.** Existing `StatusBadge` already distinguishes `UNKNOWN`,
   `STALE`, `BLOCKED`, `REPAIR_REQUIRED`, `ACCEPTED`; reuse it. Do not add a
   parallel badge.
9. **Unbounded Events join.** The Campaign Events tab renders the full embedded
   list in reverse. The stage panel must not filter/join that list client-side
   for large Campaigns; use the bounded StageTelemetry contract and link to the
   Events tab, or ask Core for a bounded filtered read.
10. **Omitted `inference` field.** Core already returns it but the Office DTO
    drops it. Do not silently add a spend surface in this slice; keep it out
    unless the frozen telemetry contract includes spend coverage.
11. **Existing formatting debt.** Raw micros and hardcoded English
    `UNMEASURED`/`NOT RECORDED` labels exist in current views. The new panel
    must not copy them; fix only strings/formatting it touches.
12. **Router/casing.** A new read that exists only on `api_router` is invisible
    to Office; a DTO that mixes snake_case and camelCase will produce silent
    `undefined` fields. Both are contract acceptance items, not UI details.
13. **Redaction.** Campaign detail currently returns raw `event.detail`; the
    trace endpoint is the redacted precedent. The stage projection must follow
    the trace discipline, not the raw event list.
14. **Manual DTO drift.** `coreApi.ts` mirrors Rust by hand; the new telemetry
    DTO needs the codegen pilot or, at minimum, an exact contract fixture test.
    Codegen is a separate SHA and never blocks the UI slice.

## 11. Handoff

- This document and its annex are the only files changed in this slice.
- No UI source, Core source, migration, Compose or test execution was performed.
- Real evidence remains `NOT_TESTED`; this is a proposal, not acceptance.
- Next step: Root confirms the consumer contract with the Core telemetry owner;
  then freeze the exact contract commit and start the UI slice against it.
