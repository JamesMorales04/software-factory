# Per-role agent runtime (S2) — internal foundation

**Status:** S2b Core wiring slice implemented on branch
`factory/agent-roles-wiring-20261125` (base `24ea78f4`). The runtime is now
invoked by a real Core Campaign flow: Campaign start freezes facts and activates
role sessions, an authenticated Core endpoint drives
Triage → Lead routing → Planner → Spec Manager, handoffs are durable and
scheduled with a persisted backpressure bound, cancellation fences sessions and
leases, startup reconciliation expires ambiguous dispatches without retry, and
a stage-transition event runs the Supervisor. The **autonomous intake cutover is
not complete**: the retained intake path still authors the plan/spec it reviews,
and the new path currently runs beside it for an already-started Campaign. S6
adds a Factory Office Campaign runtime surface over the read, prepare, handoff
replay/cancel and owner-decision endpoints, with a generated ts-rs binding. It
is fixture-core implementer self-test evidence only: no real-Core Campaign,
real preparation, provider run or independent acceptance exists. The old path
remains until the S6 removal gate.

**Authority:** [ADR-0049](../architecture/decisions/ADR-0049-per-role-agents-and-operation-supervision.md)
and the [agent roles contract](../contracts/agent-roles.md). This document
records what the runtime foundation implements and what remains open. It is not
acceptance evidence.

## S2b — Core wiring slice

Implemented in this slice:

- **Migration 0103** (`agent_runtime_core_wiring`): frozen route/definition
  revisions and runtime/supervisor policy revisions on
  `agent_campaign_facts`; `agent_campaign_specs`; append-only
  `agent_runtime_events`; `agent_campaign_runtime_state`; durable supervisor
  event JSON; and `agent_scheduler_policy_revisions` seeded at revision 1 with a
  per-field `source_manifest`. Migrations 0100-0102 remain reserved for S3-S5.
- **Facts and identities at start/authorization.** The real
  `start_lead_request`/`approve_lead_request`/`authorize_campaign` boundaries call
  `freeze_campaign_from_core`. It freezes Core facts and activates
  `lead`, `triage`, `planner` and `spec_manager` sessions with the exact route
  revision, verified route, principal and tool-pack revision. A missing route is
  recorded, not fabricated; an explicit new-path preparation is strict and fails
  closed with `AGENT_ROLES_NOT_CONFIGURED`.
- **Preparation driver.** `agent_runtime::campaign::prepare_campaign_roles` runs
  Triage (model + deterministic floors), deterministic Lead routing, Planner
  (WorkGraph validation and freeze) and Spec Manager (compile and freeze). Every
  role uses its own session, principal, model and output schema; the Lead makes
  no model call on an unambiguous route. The old bounded Lead assessment and
  planning-artifact path is not called by this driver. A stale route revision is
  `ROLE_ROUTE_STALE`, and a completed preparation replays with no second model
  call.
- **Core APIs.** Authenticated read projections for Campaign agent runtime status
  (facts, state, sessions, leases, scheduler policy, usage, handoff count),
  handoff list/detail, supervision findings/proposals/decisions, owner-only
  supervision decision, handoff replay and handoff cancel; plus
  `POST /campaigns/{id}/agent-runtime/prepare`. DTOs live in
  `native/src/agent_runtime/api.rs` and have a ts-rs codegen test.
- **Scheduler and lifecycle.** `claim_next_agent_handoff` claims the oldest
  VALIDATED handoff, refuses a writer without its exact live lease generation,
  and enforces the persisted `max_open_handoffs`; admission also applies that
  backpressure. Campaign cancellation cancels open handoffs/sessions and fences
  leases. Startup reconciliation expires leases, expires ambiguous
  DISPATCHED/ACCEPTED/RUNNING handoffs without retry, fails unconfirmed STARTING
  sessions, idles sessions with no assigned handoff after the persisted idle
  timeout, and expires stale proposals.
- **Supervisor event wiring.** An enabled supervisor policy adds the supervisor
  session to the real freeze/activation set. A stage transition is recorded as
  a durable bounded `SupervisorEvent`, run through the Supervisor's own
  session/route/handoff, persisted as a finding/proposal, and Core applies only
  the policy-permitted disposition. The assessment is recorded **before** the
  handoff is completed; a failed assessment leaves it RUNNING for
  reconciliation and never a COMPLETED handoff without a finding. Under
  `PROPOSAL_ONLY`, the automatic Core decision is `OWNER_REQUIRED`; the Lead
  cannot decide, and a final decision requires an authenticated device session
  (the shared operator bearer is not the Owner principal) plus CSRF. A second
  prepare returns the durable handoff/event/assessment without a second
  supervision model call; an event without an assessment fails closed rather
  than retrying blindly.
- **Review repairs.** Preparation is gated by exact `AUTHORIZED` Campaign state
  and live inference funding (active envelope or subscription admission) before
  any context freeze or model call. The Lead ledger uses the frozen
  `project_id`. Campaign and single-handoff cancellation are each one atomic
  transaction and the HTTP handler returns a typed error instead of a false
  success. A replayed prepare reuses the durable supervision handoff/event/
  assessment without a second model call; an event without an assessment fails
  closed. `max_open_handoffs`,
  handoff/lease expiry, and the active target session are revalidated at claim
  time. Startup reconciliation is fail-closed and expires VALIDATED handoffs and
  releases terminal-handoff leases. Scheduler policy revisions and supervision
  events are immutable. Project forbidden paths are loaded and merged with a
  Core baseline. A per-Campaign preparation lock (pruned when no waiter remains) makes a concurrent prepare
  one paid path plus one replay. The start hook refuses terminal/blocked
  Campaigns before creating facts/sessions and treats routing-fact failure as
  fatal. Malformed project forbidden-path JSON fails closed. Handoff detail JSON
  is bounded to 16 KiB per field with an explicit truncation flag.

Exact S2b gaps (not claimed):

- **Autonomous intake cutover.** `prepare_autonomous_request` still calls the
  old bounded Lead/Planner/Spec functions and freezes the old planning
  artifacts. The new driver runs on an already-started Campaign; it does not yet
  replace intake planning, so the old path remains live for new intake
  Campaigns. The negative test proves only that the new driver itself does not
  call `lead_assessments` or `planning_artifacts`.
- **Provider-stream liveness.** The scheduler/liveness policy is persisted and
  the `LivenessGuard` semantics remain unit-tested, but `GatewayAgentProvider`
  has no streaming chunk callback. Non-streaming calls therefore run with
  transport liveness and no elapsed-time failure; a streaming stall cannot yet
  be observed by the blocking gateway. No deadline or retry count was invented.
- **Other supervisor triggers.** The generic `supervise_campaign_event` accepts
  handoff failure/rejection, attempt/repair thresholds, reviewer block,
  no-progress, risk/budget/spec/provider/owner events, but only the
  stage-transition event is invoked by the current Core flow. S3-S5 must call
  the same function at their real transitions.
- **S3-S6 remain open:** Explorer/Librarian, per-WorkUnit Implementer/Repairer
  leases, reviewer fleets by identity and the final old-path removal. The S6
  Office Campaign runtime surface now consumes the S2b endpoints, but its
  browser evidence is fixture-core only and no real Campaign was prepared. No
  `PROVISION --apply`, `recovery execute` or paid inference was run by this
  slice.


## S2c-1 — frozen WorkGraph to Worker execution bridge

`materialize_agent_work_graph` maps the latest frozen `agent_frozen_work_graphs`
revision and compiled `agent_campaign_specs` revision to the existing Worker
path:

- one `agent_campaign_work_units` row per frozen unit with the exact unit paths,
  dependencies, compiled-spec hash and a unit `ActionSpec` derived from the
  Campaign's frozen root spec;
- ready root units receive one Run/Attempt/`attempt_specs` row that the existing
  Worker claim path already understands; dependent units are scheduled by the
  existing `advance_lead_task` completion hook;
- `validate_lead_attempt_lineage`, Worker claim, assignment, progress holds,
  progress checkpoints, execution-check receipts and quality/repair
  projections include the bridge unit id, so units no longer collapse to the
  Campaign id;
- unclaimed legacy queued attempts/runs/lead tasks from the retained intake plan
  are cancelled in the same transaction; a claimed/started legacy attempt blocks
  materialization with `AGENT_WORKGRAPH_MATERIALIZATION_BLOCKED`;
- `POST /campaigns/{id}/agent-runtime/materialize` is idempotent under the
  writer lock (concurrent requests reuse one bridge), checks active funding at
  the HTTP boundary, and `POST .../prepare` materializes automatically after
  freezing. Informational/terminal preparations without a WorkGraph return
  `materialization: null` instead of a 409. A newer frozen WorkGraph or
  specification revision refuses reuse of older bridge units
  (`AGENT_WORKGRAPH_REVISION_CHANGED` /
  `AGENT_WORKGRAPH_SPEC_REVISION_CHANGED`). Failed units cancel transitive
  dependents. Each unit `ActionSpec` carries the unit objective and its
  recomputed `objective_sha256`; only paths are narrowed.

Tests: prepare → materialize → `claim_attempt` → candidate → `advance_lead_task`
with the exact frozen paths, no old `lead_assessments`/`planning_artifacts`/
`lead_tasks`; scope intersection outside `ActionSpec`; separate holds and
failed execution-check receipts for two units; concurrent materialization;
terminal/informational prepare; newer-revision refusal; transitive dependent
cancellation; legacy cancellation/refusal; migrations 0105/0106 columns, FKs,
unique indexes, checks, delete protection and the V3 tool-pack table with its
composite Campaign/role primary key, immutability triggers and Campaign foreign
key.

**V3 subscription assignment (implemented).** `claim_assignment` accepts a
Campaign whose funding is an ENABLED V3 subscription policy in
`subscription_funding_policies` (there is no V2 `campaign_authorizations` row for
this shape). It revalidates the stored digest, authorization identity, binding,
provider settings revision, Owner assumption and quota, then returns
`FrozenExecutionPolicy::V3` without mutating authorization, budget or lease. It
uses the subscription route/provider/model, `TRUSTED_LOCAL_PROVIDER` execution
mode and `SUBSCRIPTION` provider mode. It rejects a missing, disabled/paused or
inconsistent V3 policy with typed `AGENT_SUBSCRIPTION_*` errors, including a
mismatched digest, an expired Owner assumption and exhausted quota. If no V3
policy exists, V2 behavior is unchanged. `record_progress_checkpoint` loads the
V3 progress policy from the same table only while it is ENABLED. The real
Worker accepts V3 in `execute_provider_assignment`, `start_provider_runtime`
and `operation_limits`, and derives `assigned_provider_binding` from the V3
route without a V2 authorization or delegation. Full tests cover V2
authorization + environment binding + MCP/skills, V3 claim/worker execution
with a fake provider running `write_file` + a frozen check and producing a
candidate, rejected unauthorized tools, MCP/skill projection when a pack is
recorded, and two-unit progress checkpoints.

The V3 Worker grant is persisted per Campaign/role in `agent_v3_tool_packs`
(migration 0107, primary key `(campaign_id, role)`) and is immutable. The Owner
may configure it through
`POST /campaigns/{id}/agent-runtime/tool-pack` **before** materialization. That
route requires an authenticated Owner device session plus the paired CSRF
cookie/header and rejects a bearer-only operator; it accepts only the
`implementer` role (the `repairer` pack is not projected yet) and canonicalizes
every gateway tool against the live role catalog, rejecting unknown tools,
server mismatches, duplicate ids and a mutating tool falsely marked read-only.
After materialization the pack is locked with typed
`AGENT_V3_TOOL_PACK_LOCKED`.
Without an Owner pack, materialization derives a default-deny `implementer`
pack from the frozen ActionSpec: `write_file` (required for any V3 tool grant),
`run_command` only when it has a frozen check. Adopted read-only Campaign skills
are included only when every skill tool is already in that pack. A replay of a
Campaign materialized before 0107 repairs the missing pack from the same frozen
ActionSpec instead of leaving `AGENT_V3_TOOL_PACK_REQUIRED` without a recovery
path. `claim_assignment` revalidates the pack against the frozen ActionSpec so a
tampered or widened pack is refused instead of silently granting tools.

Core never replaces a V3 pack's `gateway_tools` with the full role catalog:
`worker_claim` intersects the declared pack with the live role catalog (and the
GitHub scope), re-checks each tool's server and `read_only` against that catalog,
and returns the catalog summary rather than trusting the persisted flag. A
one-tool pack receives exactly that tool; an undeclared tool, an unknown tool or
a metadata mismatch fails closed (`AGENT_V3_TOOL_PACK_UNAVAILABLE`/
`AGENT_V3_TOOL_PACK_INVALID`). The V3 provider binding now derives its Campaign
identity from the Campaign row when there is no V2 authorization row, so a
gateway-enabled V3 claim can resolve its provider route. An owner-configured
pack may add a read-only centralized `gateway_call` tool; no model output can
create or widen it. Pack rows are immutable and FK-bound but are not
cryptographically signed or digest-bound to an attempt grant; live catalog
revalidation at claim is the control in this slice. The Owner envelope remains
V2 for billable Campaigns; V3 is the subscription funding envelope.

Unit write paths come from the frozen WorkGraph plan, not an Owner file list.
`ProjectConfig.allowed_paths` and the ActionSpec are the outer boundary and may
be the explicit project root `.`; each unit's planned paths are validated
against that boundary, `../` escapes and unsafe components are rejected, and the
unit ActionSpec carries those planned paths. If Campaign facts declare no path
scope, the ActionSpec and authorization scopes still bound the unit, and an
empty configured project scope fails closed rather than inventing files.

**Still open:** the new Implementer/Repairer role runners and reviewer fleets
are S4/S5; this bridge uses the existing Worker. The derived V3 pack covers
`write_file`/`run_command`; the `repairer` pack is neither derived nor accepted
by the Owner route yet. The retained
intake cutover and provider-stream liveness gaps remain.

## Implemented in this slice

### `factory.handoff.v1`

`native/src/agent_handoff.rs` implements the complete envelope and validation
order:

1. schema literal, unknown fields, required identities, timestamp syntax,
   authority/credential field rejection and byte bound;
2. canonical SHA-256 request digest over the immutable fields (excluding
   `handoff_id`, `created_at`, `expires_at`, `revision`);
3. replay lookup by `(campaign_id, from_role, to_role, task, idempotency_key)`
   **before** expiry, lease and campaign-state checks;
4. only a new key checks the task edge, expected schema, parent chain/cycle and
   depth, campaign/operation state, expiry, from/to session and principal,
   write lease, path/risk/assurance echoes, context manifest and provider route.

`native/src/db/agent_runtime.rs` persists the envelope, append-only receipts and
all ten lifecycle states (`CREATED` through `EXPIRED`). Both the `CREATED` and
`VALIDATED` receipts are written in the admission transaction. The five-field
unique index replaces the S1 prepared `(campaign_id, idempotency_key)` key.
Admitting a replay performs no state change and no model call.

Admission does **not** trust caller-supplied facts. Core loads the campaign
status, frozen `agent_campaign_facts`, from/to sessions, parent chain and lease
from DB. Risk/assurance, allowed **and forbidden** paths, the canonical
tool-pack revision and the output-byte bound are Core echoes; a missing or forged
row fails closed. Forbidden paths are applied with the parent/child rule, so an
allowed parent that contains a forbidden descendant is rejected. The lease
generation is part of the envelope and canonical digest, so a stale holder is
rejected after reallocation. Tool-pack revisions are frozen per role, not once
per Campaign.

`RUNNING -> COMPLETED` is refused unless a durable `role_verdicts` row is
`VALID`, matches the handoff id, target role, role session, campaign/operation
and expected schema. A VALID verdict also re-runs the schema/domain validator for
its output before it is recorded.

### Lead coordinator

`native/src/agent_runtime/routing.rs` is a deterministic routing state machine.
It reads Core facts and returns one of:

- a complete `factory.routing_decision.v1` without a model call;
- an explicit `ModelRequired` for genuinely ambiguous state;
- an owner escalation for a hard stop, owner hold or pending owner-only
  supervision decision;
- `none` for a terminal or complete route.

The Lead output has no plan, WorkGraph, specification, ChangeSet or review
field. `validate_routing_decision` rejects a target that the current state does
not allow. `routing_handoff` builds the only handoff the Lead may emit and copies
risk, assurance, paths, tool-pack revision and byte bounds from Core material.

### Independent specialist agents

`native/src/agent_runtime/mod.rs` runs Triage, Planner, Spec Manager, Lead
Coordinator and Supervisor against their own role view, session, principal,
effective route, tool pack and output schema:

- Triage decodes `factory.triage_decision.v1`, then applies the deterministic
  floors with `agentic::triage` and `merge_model_decision`; a model can only
  raise route/assurance. Every runner verifies the call context session,
  principal, campaign/operation and (for the Lead) routing snapshot identity.
- Planner decodes `factory.work_graph.v1` and validates cycles, paths, unit
  bounds and path conflicts with `agentic::validate_work_graph`.
- Spec Manager decodes `factory.spec_draft.v1`, requires every requirement to
  name a validated WorkGraph unit, then compiles the frozen spec.
- Lead uses the routing state machine and only calls its model for ambiguous
  state.
- Supervisor decodes a finding plus optional proposal, validates event identity
  (campaign, operation, supervisor session), policy limits and evidence, and
  returns it to Core; it never applies it.

No agent calls another agent. Core creates the next handoff. The Lead `none`
decision is valid only when the route is terminal, read-only or complete; a
model cannot use `none` to skip triage/planning, and supervision may route before
triage is recorded.

### Effective route and ledger

`ExecutableAgentRoute::from_view` requires `executable=true`, no blockers, an
enabled route, the code-owned tool pack, a complete verified capability record
and verified structured-output/tool-call capability. A FAILED probe or a
declared-but-unverified capability fails with a typed `ROLE_CAPABILITY_*`
blocker before any provider call.

`GatewayAgentProvider` uses the existing `ModelGateway`, model-call reservation
ledger and shared inference ledger under the new `AGENT` model-call role. The
shared inference ledger keeps the existing stable `AUXILIARY` role; the exact
role is canonical in `purpose=agent:<role>:<schema>` and `role_usage.role`. The
campaign id is the funding scope. There is no silent fallback: only the
effective route is used and each successful call records
provider/model/revision/tokens/cost/measured latency/`usage_known` in the
append-only `role_usage` ledger. Fake tests report zero latency.

### Supervisor and limits

`native/src/agent_runtime/supervisor.rs` implements:

- policy-gated triggers (stage transition, failed attempts, repeated repair,
  reviewer block, no-progress checkpoints, risk change, budget warning,
  specification ambiguity, repeated provider failure, owner message);
- evidence, finding/proposal shape, dedupe, cooldown and intervention limits;
- `PROPOSAL_ONLY`: only the Owner decides, and a Lead decision is rejected with
  `LeadCannotApply`;
- `PROPOSAL_WITH_BOUNDED_PAUSE`: Core may apply only a bounded `PAUSE`; every
  other decision needs the Owner;
- `ESCALATE` and `ABORT` always require the Owner;
- `REPLAN` starts a Planner handoff and a WorkGraph is accepted only with the
  Planner handoff completed plus a matching VALID `role_verdicts` receipt
  (`accept_replan_work_graph`);
- a deterministic no-progress view that no supervisor `CONTINUE` can clear.

Findings, proposals and decisions are durable. Both assessment and decision
reload the effective `agent_supervisor_policy_view` from DB; every finding and
proposal stores that policy revision. A proposal from a different revision is
moved to `EXPIRED`, never applied. The transaction also reloads dedupe, cooldown
and intervention counters, derives `requires_owner` from policy (not the model),
and appends one decision. `OWNER_REQUIRED` is a recoverable wait state: the Owner
may make the final decision once; a further final decision is a conflict.

`LivenessGuard` applies the streaming guard only when `streaming=true` and never
fails a non-streaming call by elapsed time while its transport is alive. It is a
policy helper with deterministic tests; it is not yet wired into the blocking
gateway call because this candidate has no provider-stream chunk callback.
Leases bind campaign, operation, work unit, role, principal, session, paths,
generation, TTL and expiry. Creation validates the active session/principal and
frozen allowed **and forbidden** path scope; renewal keeps the holder's
generation and is allowed only before expiry; a new owner for the same work unit
receives a higher generation, so a stale holder is fenced. Release requires an
actor; `expire_agent_leases` fences elapsed ACTIVE leases. Handoff and session
cancellation are explicit Core transitions.

## Tests run (implementer self-test)

```sh
cargo fmt --all -- --check
cargo check --all-targets --features test-support
cargo clippy --all-targets --features test-support -- -D warnings
cargo test --lib agent_
cargo test --lib db::agent_runtime
cargo test --test migration_agent_roles_legacy
cargo test --features test-support --bin factory-core agent_role
cargo test --features test-support --bin factory-core model_call
```

`cargo test --lib` also ran the full library suite: 1471 passed, 4 ignored.

The tests cover:

- canonical digest, replay before expiry/lease/terminal state, duplicate digest,
  role edges, sessions/principals, leases, paths, risk/assurance echoes,
  authority fields, parent cycle/depth, expiry, context and state transitions;
- durable five-field idempotency, CREATED+VALIDATED receipts, append-only
  receipts/verdicts/findings/usage, one active writer, lease expiry/renewal/reaper,
  stale-holder fencing, forbidden-path rejection in handoff/lease/verdict,
  cancellation, completion verdict gate, supervision policy revision persistence
  and per-role usage;
- migrations 0094/0095/0096 preserving existing model-call rows, keeping all
  five model-call indexes after the table rebuild, and adding the runtime
  tables, campaign facts, append-only triggers and supervisor fields;
- distinct fake models per role and the exact effective route in every call;
- a blocked FAILED/unverified route performing no provider call;
- Planner cycle and Spec Manager unknown-unit rejection;
- Lead deterministic versus model routing, no artifact fields and refusal of a
  premature `none`; supervision routing before triage; stale supervisor policy
  proposals expiring; OWNER_REQUIRED follow-up;
- Supervisor trigger/limit/dedupe/cooldown surviving a reload, derived
  `requires_owner`, owner-only `ESCALATE`/`ABORT`, `PROPOSAL_ONLY` Lead/Core
  rejection, bounded pause, double-decision rejection and no-progress hold;
- Lead handoff admission → Planner run → verdict → handoff completion → replay
  with exactly one provider call;
- non-streaming and streaming liveness semantics.

These are **implementer self-tests**. They are not independent verification,
Quality Gate acceptance, a real provider run or Office acceptance.

### S2b tests added

```sh
cargo test --lib --features test-support agent_runtime::campaign
cargo test --lib --features test-support db::agent_runtime
cargo test --lib --features test-support db::agent_workgraph
cargo test --test migration_agent_roles_legacy --features test-support
cargo test --features test-support --bin factory-core agent_runtime_routes_require_auth
cargo test --features test-support --bin factory-core supervision_owner_decision
cargo test --features test-support --bin factory-core campaign
cargo test --features test-support --bin factory-core lead_
cargo test --features test-support --bin factory-core agent_role
```

The S2b tests cover: deterministic Triage → Lead → Planner → Spec preparation
with three distinct fake models and no Lead model call; frozen route/policy
revisions and active per-role sessions; replay with no second model call;
concurrent prepare producing one paid path and one replay; a stale route
revision, a non-AUTHORIZED Campaign, and missing inference authorization all
rejected before any call; the frozen `project_id` in the Lead ledger; scheduler
claim, handoff/lease/session validation and persisted `max_open_handoffs`;
atomic campaign and single-handoff cancellation fencing sessions/leases;
ambiguous/validated dispatch reconciliation without retry; unconfirmed STARTING
session failure; enabled supervisor staffing; stage-transition supervision with
an owner-only `PROPOSAL_ONLY` proposal and a rejected Lead decision; a failed
assessment leaving no COMPLETED handoff; owner-session/CSRF enforcement;
migration 0103 columns, constraints and immutability triggers; migration 0105
WorkGraph bridge schema/constraints/trigger; prepare → materialize → Worker
claim → candidate → stage with exact frozen unit paths and no old plan; legacy
cancellation/refusal; bounded detail JSON; and authenticated Core read routes.

Full library suite: 1492 passed, 4 ignored. Core binary suite: 156 passed.


## Not implemented / exact gaps

- **Autonomous intake call site.** `native/src/bin/core.rs` still uses the
  bounded Lead assessment/planning path to author the plan/spec that intake
  reviews. S2b added a real per-role preparation driver and a strict Core
  endpoint for a started Campaign, but it did not cut intake over. The old path
  is retained until parity and tests are reviewed.
- **Backpressure/queue.** The persisted `max_open_handoffs` is enforced at
  admission and by `claim_next_agent_handoff`; there is no background scheduler
  loop that drains a queue, and provider/tool concurrency is not consumed yet.
- **Scheduler and liveness wiring.** The runtime has no Campaign scheduler loop
  or provider-stream progress callback. The persisted streaming guard is not
  applied to the blocking gateway; non-streaming calls use transport liveness and
  are never failed by elapsed time.
- **Other supervisor triggers.** Only the stage-transition event is invoked by
  the current Core flow; the other trigger classes are accepted by
  `supervise_campaign_event` but must be called by their real S3-S5 transitions.
- **Startup reconciliation.** `STARTING`/`ACTIVE` sessions, dispatched handoffs,
  expired leases and stale proposals are reconciled at Core startup. A
  provider-specific session probe does not exist yet, so an unconfirmed
  STARTING session is failed rather than adopted.
- **Core HTTP API and Office.** The read/replay/cancel/prepare endpoints exist
  and the S6 Office Campaign runtime surface consumes them with
  `office/src/generated/agentRuntime.ts`. The prepare response and the
  replay/cancel/decision receipts still lack dedicated generated DTOs; Office
  refreshes the typed projections instead of declaring hand-written copies. The
  browser evidence is fixture-core implementer self-test, not real-Core
  acceptance.
- **Supervisor policy breadth.** Enabled, the base triggers plus risk, budget,
  specification ambiguity, provider failure, owner message and the no-progress
  checkpoint floor are persisted. Apply modes, pause scope, per-window limits
  and the remaining contract fields still need a policy revision.
- **Explorer/Librarian (S3)**, **per-WorkUnit Implementer/Repairer leases
  (S4)**, **reviewer fleets by identity (S5)** and **S6 Office completion**.
- **Real provider run (S7).** No paid inference ran in these tests. The gateway
  adapter compiles and uses the existing ledger, but a real authorized call is
  not evidence at this candidate.
- **Fallback.** Explicit per-role fallback remains disabled by default and is
  not exercised by the new runtime. No silent fallback exists.

## Review repairs in this candidate

The first review required changes before Core wiring. This candidate:

- fixes the 0095 index rebuild (explicit legacy index drops plus a five-index
  `pragma_index_list` test);
- loads handoff facts from DB instead of trusting the caller;
- binds session principals and lease identity/TTL/generation and adds the lease
  reaper;
- requires a matching VALID verdict to complete a handoff and validates role
  output against the handoff's allowed/forbidden scope and the frozen
  `work_graph_revision`;
- makes supervision findings/proposals/decisions transactional and durable,
  derives owner requirements from policy, and rejects a second decision;
- refuses a premature Lead `none`, allows supervision before triage, and keeps
  supervisor routing before the triage gate;
- adds append-only triggers, `usage_known`, measured gateway latency and the
  canonical AUXILIARY ledger-role note;
- validates tool-pack revision/output bounds, event identity and call context,
  persists the CREATED receipt and pins handoff identity;
- applies frozen forbidden paths in handoff admission, leases and verdict
  validation; binds lease generation in the digest; loads the supervisor policy
  revision from DB and expires stale proposals; scopes verdict validation to the
  handoff and frozen WorkGraph; loads a durable Planner receipt for replans.
- freezes one tool-pack revision per role and requires the complete role map to
  match each executable route; loads Planner scope and the exact frozen
  WorkGraph revision for Spec Manager; verifies the frozen WorkGraph digest;
  computes a new lease generation under the writer lock; binds target session
  principals to the provisioned `(role, identity)` principal; persists the Owner
  decision reason; and validates proposal evidence hashes and durable supervisor
  event triggers.
- persists Core-owned triage signals and the routing snapshot; verdict validation
  reads them from DB and fails closed when absent, never from handoff `inputs`.
- `Plan` no longer requires a spec revision, because a first plan can precede
  specification.

The second review additionally required:

- explicit forbidden-path application from `agent_campaign_facts` in admission,
  leases and verdict validation;
- effective `agent_supervisor_policy_view` reload plus persisted policy
  revision on findings/proposals, stale-proposal expiry and recoverable
  `OWNER_REQUIRED` follow-up without a second final decision;
- exact lease generation in the envelope/digest, renewal that keeps the holder
  generation, and reallocation that increases it to fence the stale holder;
- task-specific constraints, object-only `inputs`, target campaign/operation
  session binding, handoff-scoped verdict validation, frozen tool-pack revision
  and executable-route checks;
- durable Planner receipt loading for replan acceptance, measured output-byte
  bounds, supervisor trigger/evidence/target coherence and the remaining
  proposal-immutability fields.

These are still implementer self-tests and require re-review.

## S2d — tool acquisition, trusted catalog and temporary grants

Implemented in this slice (branch `factory/agent-tool-grants-20261125`, rebased
on S2c `951e1191`):

- **Migration 0108** adds revisioned `agent_tool_grant_policy_revisions`/heads
  and append-only policy audit, trusted `agent_tool_catalog_sources`/entries,
  immutable `agent_tool_grants` with one-way state transitions and grant audit,
  plus acquisition and Owner-request ledgers. **0109** adds the
  `replan_handoff_id` fence. The deployment policy seeds the S2d Owner split:
  every class except `NETWORK`, `SECRETS` and the not-yet-transportable
  `EXECUTE_ARBITRARY` is auto-granted, with explicit field-level
  `source_manifest` and TTL/replan bounds.
- **Deterministic domain** (`native/src/agent_tools.rs`): capability classes,
  policy validation (disjoint/exhaustive class sets), trusted-source and role
  checks, scope/TTL validation, missing-tool resolution states, grant digests
  and one `compile_session_tools` intersection. A model can propose a tool
  need; it cannot create a source, policy, grant or scope.
- **Persistence and APIs** (`native/src/db/agent_tools.rs`, Core routers):
  policy get/put/reset/audit (deployment or Campaign), catalog list/register/
  trust, grants list/get/revoke, acquisition-request list/resolve, and pending
  Owner request approve/deny. DTOs are ts-rs types; auth/CSRF/origin reuse the
  existing device-session surface. Office UI is intentionally deferred to S6b.
- **Claim integration.** `load_assignment` derives the exact WorkUnit paths from
  the frozen bridge, asks Core to resolve only the pack-declared tools, then
  projects the pack ∩ trusted catalog ∩ ACTIVE grants ∩ role/scope set. The
  HTTP handler never replaces that set with the full role catalog; S2c's
  `restrict_gateway_tools` remains the final live-gateway and GitHub-scope gate
  and prunes a grant whose tool did not survive it.
- **Worker enforcement.** A V3 assignment carries `toolGrants` and
  `toolGrantRequired`. The Worker rejects a local call without the exact live
  grant (attempt, WorkUnit, TTL, path/argv) and sends `grantId` for gateway
  calls; Core revalidates it against the live lease, attempt, tool, TTL and
  scope before calling the gateway. Forged, expired, revoked, cross-attempt and
  class/source-mismatched grants are rejected.
- **Owner-only classes.** `NETWORK`/`SECRETS`/`EXECUTE_ARBITRARY` create a
  non-blocking `OWNER_PENDING` request; approval rechecks the policy revision
  and issues the grant. The default auto policy does not grant them.
- **External effects.** `EXTERNAL_SIDE_EFFECT` grants are one-shot at the
  gateway and never replace delivery/PR/merge authorization.
- **`EXECUTE_ARBITRARY`.** Owner-gated because the Worker has no `exec`
  transport; the catalog/grant path is lease-bound and no-network/no-secret, but
  the class is not announced as auto-grantable until the tool is real.
- **Missing-tool replan dispatch.** A `REPLAN_REQUIRED` request admits and
  dispatches a real Lead→Planner `plan` handoff to the active Planner session,
  records `TOOL_REPLAN_DISPATCHED`, and stores the handoff id under a CAS
  dispatch-token lease. Concurrent resolutions create exactly one handoff; a
  repeated resolution reuses the open one. The HTTP/Core path evaluates
  `tool_replan_runner_available` (master key, active Planner session, executable
  route), then calls `run_tool_replan` with `ConfiguredAgentProvider`; the
  runner claims the handoff with a state-guarded DISPATCHED → ACCEPTED CAS,
  runs `run_planner`, records the verdict, completes it and marks the request
  `RESOLVED` (`REPLAN_COMPLETED`). Without a runner it
  escalates with `REPLAN_RUNNER_UNAVAILABLE`; a model/runner failure escalates
  with `REPLAN_RUNNER_FAILED`. The deterministic test uses `FakeAgentProvider`
  through the same runner; a catalog/grant-resolvable tool must not dispatch a
  replan or touch a provider session.
- **Owner authority.** Policy writes, catalog registration/trust, grant revocation and
  Owner request decisions require a browser device session plus CSRF; bearer-only
  operator requests are rejected. NETWORK, SECRETS and EXECUTE_ARBITRARY cannot
  be moved to auto-grant. A NETWORK call must send exactly `{url}`; extra keys
  fail closed.

Deterministic tests cover the default class split, trusted/untrusted sources,
new-MCP trust, auto-grant for write/frozen/arbitrary/MCP, Owner-only
network/secrets, TTL/expiry, exact unit paths with a `.` project boundary and
`../secret` rejection, forged/cross-attempt grants, missing-tool replan before
escalation, the V3 claim projection, schema/immutability constraints and the
API auth/CSRF/typed-error surface. No paid inference, Compose journey or Office
browser surface is claimed.

## Negative evidence for the current cutover state

- The old Lead structured-call path is still present, by design; no removal is
  claimed.
- The new Lead routing schema cannot carry `units`, `requirements`,
  `changeSet`, a verdict, `approved` or an authorization field; serde rejects
  unknown fields.
- A non-Lead role cannot emit a handoff (`role_can_emit`), and a role cannot hand
  off to itself.
- A model cannot supply risk/assurance: a mismatch with the Core-frozen value is
  `HANDOFF_SCOPE_VIOLATION`.
- A supervisor proposal cannot be applied by the Lead; `PROPOSAL_ONLY` Core
  decisions return `OWNER_REQUIRED`; `ESCALATE`/`ABORT` return `OWNER_REQUIRED`
  without an Owner actor.
