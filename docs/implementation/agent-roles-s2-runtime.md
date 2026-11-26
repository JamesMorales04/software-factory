# Per-role agent runtime (S2) — internal foundation

**Status:** Fourth P1 review repairs implemented on branch
`factory/agent-roles-runtime-20261125`; re-review required. Internal-only: there
is **no Office surface**, no new Core HTTP endpoint and no cutover. The current
product still uses the three model-backed roles and the bounded Lead structured
calls. The old path is intentionally retained until parity, independent
verification and the S6 removal gate.

**Authority:** [ADR-0049](../architecture/decisions/ADR-0049-per-role-agents-and-operation-supervision.md)
and the [agent roles contract](../contracts/agent-roles.md). This document
records what the runtime foundation implements and what remains open. It is not
acceptance evidence.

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

## Not implemented / exact gaps

- **Core call-site wiring.** `native/src/bin/core.rs` still uses the bounded
  Lead assessment/planning path. The new runtime is a library foundation with
  durable methods; no production campaign invokes it yet. This is deliberate:
  the old path is retained until parity and tests are reviewed. This also means
  campaign facts must be frozen by the future Core call site before any runtime
  handoff; the DB fails closed if they are missing.
- **Backpressure/queue.** No scheduler/queue integration; `max_open_handoffs`
  and provider/tool concurrency are not consumed by the runtime yet.
- **Scheduler and liveness wiring.** The runtime has no Campaign scheduler loop,
  queue/backpressure integration or provider-stream progress callback yet. Lease
  records and `LivenessGuard` semantics exist, but Core dispatch does not consume
  them.
- **Core HTTP API and Office.** No handoff, supervision or per-role usage
  endpoint and no Office role matrix/handoff ledger/supervision panel. The
  Office lane owns those surfaces; this slice makes no user-facing claim.
- **Supervisor policy breadth.** Enabled, the base triggers plus risk, budget,
  specification ambiguity, provider failure, owner message and the no-progress
  checkpoint floor are persisted. Apply modes, pause scope, per-window limits
  and the remaining contract fields still need a policy revision.
- **Startup reconciliation.** `STARTING`/`ACTIVE` sessions and dispatched
  handoffs are persisted but Core restart reconciliation is not wired.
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
