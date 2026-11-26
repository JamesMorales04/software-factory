# Per-role Campaign runtime in Factory Office (S6)

**Status:** implementer self-test surface over the S2b Core API on branch
`factory/agent-runtime-office-20261125` (base `daf45385`). It consumes the
typed projections in `native/src/agent_runtime/api.rs` through the generated
`office/src/generated/agentRuntime.ts` binding. It is **not** independent
acceptance, a real-Core Campaign, a real preparation run, a provider run or a
Quality Gate decision.

**Authority:** [ADR-0049](../architecture/decisions/ADR-0049-per-role-agents-and-operation-supervision.md),
the [agent roles contract](../contracts/agent-roles.md) and the
[S2 runtime record](agent-roles-s2-runtime.md).

## Surface

The Campaign detail page gains an `Agent runtime` tab. It reads:

- `GET /campaigns/{id}/agent-runtime` — frozen facts, runtime stage/pause/hard
  stop, role sessions, write leases, scheduler policy and per-role usage.
- `GET /campaigns/{id}/agent-handoffs` and
  `GET /campaigns/{id}/agent-handoffs/{handoffId}` — the validated
  `factory.handoff.v1` ledger and its append-only receipts.
- `GET /campaigns/{id}/agent-supervision` — findings, proposals and Core
  decisions.

It invokes exactly four authenticated Core mutations:

- `POST /campaigns/{id}/agent-runtime/prepare` (explicit confirmation and
  cost/effect explanation). Office enables it only for an AUTHORIZED Campaign
  with no pause/hard stop, no existing handoff and a runtime stage of `INTAKE`
  or no runtime state yet. Core additionally requires a live inference envelope
  or subscription admission and fails closed before any model call. Core
  freezes facts and activates sessions when they do not exist yet. A route
  change unmounts/resets the surface; the confirmation names the Campaign and
  a stale target is refused before any Core call.
- `POST /campaigns/{id}/agent-handoffs/{handoffId}/replay` (prior receipt only);
- `POST /campaigns/{id}/agent-handoffs/{handoffId}/cancel` (non-terminal
  states only, with a required reason);
- `POST /campaigns/{id}/agent-supervision/{proposalId}/decision`
  (owner-only, with a required reason and an authenticated Owner device
  session; the shared operator token is not an Owner principal).

The tab also reads `GET /agent-roles` for the code-owned role definition
(tool pack, role class, read-only/write flags). If that request fails, the
frozen session projection remains visible and the definition is marked
unavailable; no definition is invented.

## Visible state and sources

- Preparation: Campaign status, Core stage, facts-frozen time (or the explicit
  "will freeze" note), runtime running/paused/hard-stop state, open handoff
  count and the exact reason a disabled Prepare control cannot act.
- Frozen facts: campaign/project/operation, risk, assurance, allowed and
  forbidden paths, output-byte bound, runtime/supervisor policy revisions,
  actor/timestamps and the per-role tool-pack, route and definition revision
  maps. All are read-only.
- Role sessions: role, session, identity, principal, state, exact provider/
  model and route revision, definition revision and frozen tool pack. Role
  authority and tool packs carry an explicit read-only reason.
- Write leases: work unit, role, session, paths, generation, state and expiry.
- Handoffs: route, task/schema, state, risk/assurance, spec/graph revision,
  reviewer role, lease/generation, timing and actions. The detail shows the
  envelope inputs, constraints, evidence references, context manifest and every
  receipt. Core bounds each detail JSON to 16 KiB and the projection carries an
  explicit truncation flag; Office shows the truncation warning. Raw prompts
  and credentials are not part of the projection.
- Supervision: findings (trigger, category, severity, summary, confidence,
  policy revision), proposals (decision, target role, reason, risk,
  owner-requirement, state, expiry) and decisions (disposition, applied
  transition, actor, reason, policy revision). `OWNER_REQUIRED`, `PENDING`,
  `APPLIED`, `REJECTED`, `DEFERRED` and `EXPIRED` are rendered from Core state.
- Scheduler limits: every DTO field, including the open-handoff backpressure
  bound, with its per-field source from
  `sourceManifest`, plus revision, actor and reason. Streaming and
  non-streaming guards are labelled as liveness bounds, not call deadlines.
- Usage: per-role measured tokens/cost/latency/outcome and an explicit
  `UNMEASURED` marker. Totals never estimate unmeasured calls and are labelled
  telemetry, not a productivity cap.

## Loading, empty, error, offline and recovery

- Initial load: explicit loading state; a failed status projection is a typed
  `ErrorState` with retry.
- Partial failure: handoff/supervision/role-definition errors are scoped to
  their section while the last status projection stays visible.
- Offline: the last projection remains visible with an offline notice; no state
  is inferred.
- Stale: a failed refresh keeps the last projection and announces staleness;
  retry reloads.
- Typed errors: `CoreApiError` status/code/message is rendered without inventing
  a code. Prepare, replay, cancel and decision failures refresh the projection
  because Core may have advanced state before failing.
- Late responses: a request generation counter discards stale status and
  handoff-detail responses after unmount or a newer request.
- Campaign changes: the CampaignDetail loading gate, a keyed runtime surface
  and an internal reset drop open confirmations, selected handoffs,
  supervision decisions and notices; Core status from Campaign A is never
  rendered under Campaign B.
- Selected handoff: refresh and replay reload the selected detail from the
  Campaign-scoped endpoint; a 404 for an out-of-Campaign handoff is rendered as
  a typed error and the previous detail is cleared.

## Generated binding gap

The S2b Rust codegen test writes module-local `type` declarations. The Office
drift script `scripts/ci/check-agent-runtime-generated.sh` runs that test and
prefixes `export` deterministically; Core source is not edited and no DTO is
hand-written. The prepare response (`CampaignPreparation`) and the
replay/cancel/decision receipt responses do not have generated DTOs at this
candidate. Office consumes `void` for those responses and refreshes the typed
projections instead of declaring hand-written copies.

## Verification performed

- `npm run typecheck`
- `npm run lint`, `npm run lint:typed`, `npm run knip`
- `npm test` (60 files / 543 tests)
- `npm run test:browser` (4 files / 6 tests)
- `npm run build`
- `node e2e-browser/campaign-agent-runtime-acceptance.mjs` — real Chromium over
  a stateful `/core-api` fixture, 14 checks, axe WCAG 2.2 A/AA scans at 1440,
  834, 390 and 320 px with zero serious/critical findings.
- `scripts/ci/check-agent-runtime-generated.sh` — Rust-derived binding drift
  check in the canonical development container.

## Not tested

- Real Core: **NOT_TESTED**. The browser journey uses a deterministic fixture.
- Real Campaign and `POST /agent-runtime/prepare`: **NOT_TESTED**. No Core
  Campaign was created or prepared, so the new AUTHORIZED/inference-admission
  gate and the Owner device-session gate were not exercised against real Core.
- Provider/model call and credential: **NOT_TESTED**. No paid inference ran.
- Independent verification, independent browser acceptance and the Quality
  Gate: **NOT_TESTED / NOT_CLAIMED**.
- Autonomous intake cutover and old-path removal: not part of this slice.

## Honest limits

- The tab is an operator projection, not authority. It cannot edit facts, role
  routes, tool packs, policies or leases.
- The Prepare control intentionally does not offer a retry after a partial
  preparation; it points to the handoff ledger because re-dispatching could
  repeat model work. A resume design is future work.
- A `CampaignPreparation` generated DTO and typed mutation receipts would
  remove the remaining `void` response handling.
