# Per-role agent runtime (S2) — internal foundation

**Status:** Implementer self-test complete on branch
`factory/agent-roles-runtime-20261125`. Internal-only: there is **no Office
surface**, no new Core HTTP endpoint and no cutover. The current product still
uses the three model-backed roles and the bounded Lead structured calls. The
old path is intentionally retained until parity, independent verification and
the S6 removal gate.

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
all ten lifecycle states (`CREATED` through `EXPIRED`). The five-field unique
index replaces the S1 prepared `(campaign_id, idempotency_key)` key. Admitting a
replay performs no state change and no model call.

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
  raise route/assurance.
- Planner decodes `factory.work_graph.v1` and validates cycles, paths, unit
  bounds and path conflicts with `agentic::validate_work_graph`.
- Spec Manager decodes `factory.spec_draft.v1`, requires every requirement to
  name a validated WorkGraph unit, then compiles the frozen spec.
- Lead uses the routing state machine and only calls its model for ambiguous
  state.
- Supervisor decodes a finding plus optional proposal, validates policy limits
  and returns it to Core; it never applies it.

No agent calls another agent. Core creates the next handoff.

### Effective route and ledger

`ExecutableAgentRoute::from_view` requires `executable=true`, no blockers, an
enabled route, the code-owned tool pack, a complete verified capability record
and verified structured-output/tool-call capability. A FAILED probe or a
declared-but-unverified capability fails with a typed `ROLE_CAPABILITY_*`
blocker before any provider call.

`GatewayAgentProvider` uses the existing `ModelGateway`, model-call reservation
ledger and shared inference ledger under the new `AGENT` ledger role. The
campaign id is the funding scope; the exact role is recorded in `purpose` and in
`role_usage`. There is no silent fallback: only the effective route is used and
each call records provider/model/revision/tokens/cost/latency.

### Supervisor and limits

`native/src/agent_runtime/supervisor.rs` implements:

- policy-gated triggers (stage transition, failed attempts, repeated repair,
  reviewer block, no-progress);
- evidence, finding/proposal shape, dedupe, cooldown and intervention limits;
- `PROPOSAL_ONLY`: only the Owner decides, and a Lead decision is rejected with
  `LeadCannotApply`;
- `PROPOSAL_WITH_BOUNDED_PAUSE`: Core may apply only a bounded `PAUSE`; every
  other decision needs the Owner;
- `ESCALATE` and `ABORT` always require the Owner;
- `REPLAN` starts a Planner handoff and a WorkGraph is accepted only with the
  Planner receipt (`accept_replan_work_graph`);
- a deterministic no-progress view that no supervisor `CONTINUE` can clear.

`LivenessGuard` applies the streaming guard only when `streaming=true` and never
fails a non-streaming call by elapsed time while its transport is alive. It is a
policy helper with deterministic tests; it is not yet wired into the blocking
gateway call because this candidate has no provider-stream chunk callback.
Leases carry a generation, TTL and one-active-writer unique index. Handoff and
session cancellation are explicit Core transitions.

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

`cargo test --lib` also ran the full library suite: 1450 passed, 4 ignored.

The tests cover:

- canonical digest, replay before expiry/lease/terminal state, duplicate digest,
  role edges, sessions/principals, leases, paths, risk/assurance echoes,
  authority fields, parent cycle/depth, expiry, context and state transitions;
- durable five-field idempotency, append-only receipts, one active writer,
  cancellation, verdicts, supervision records and per-role usage;
- migrations 0094/0095 preserving existing model-call rows while adding the
  `AGENT` ledger role and the runtime tables;
- distinct fake models per role and the exact effective route in every call;
- a blocked FAILED/unverified route performing no provider call;
- Planner cycle and Spec Manager unknown-unit rejection;
- Lead deterministic versus model routing, with no artifact fields;
- Supervisor trigger/limit/dedupe/cooldown, Owner-only `ESCALATE`/`ABORT`,
  `PROPOSAL_ONLY` Lead rejection, bounded pause and no-progress hold;
- Lead handoff admission → Planner run → verdict → handoff completion → replay
  with exactly one provider call;
- non-streaming and streaming liveness semantics.

These are **implementer self-tests**. They are not independent verification,
Quality Gate acceptance, a real provider run or Office acceptance.

## Not implemented / exact gaps

- **Core call-site wiring.** `native/src/bin/core.rs` still uses the bounded
  Lead assessment/planning path. The new runtime is a library foundation with
  durable methods; no production campaign invokes it yet. This is deliberate:
  the old path is retained until parity and tests are reviewed.
- **Scheduler and liveness wiring.** The runtime has no Campaign scheduler loop,
  queue/backpressure integration or provider-stream progress callback yet. Lease
  records and `LivenessGuard` semantics exist, but Core dispatch does not consume
  them.
- **Core HTTP API and Office.** No handoff, supervision or per-role usage
  endpoint and no Office role matrix/handoff ledger/supervision panel. The
  Office lane owns those surfaces; this slice makes no user-facing claim.
- **Supervisor policy breadth.** The S1 `AgentSupervisorPolicy` covers enabled,
  triggers, intervention bound, mode, cooldown and escalation. The broader
  contract fields (apply modes, pause scope, per-window limits, full trigger set)
  still need a policy revision.
- **Startup reconciliation.** `STARTING`/`ACTIVE` sessions and dispatched
  handoffs are persisted but Core restart reconciliation is not wired.
- **Explorer/Librarian (S3)**, **per-WorkUnit Implementer/Repairer leases
  (S4)**, **reviewer fleets by identity (S5)** and **S6 Office completion**.
- **Real provider run (S7).** No paid inference ran in these tests. The gateway
  adapter compiles and uses the existing ledger, but a real authorized call is
  not evidence at this candidate.
- **Fallback.** Explicit per-role fallback remains disabled by default and is
  not exercised by the new runtime. No silent fallback exists.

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
