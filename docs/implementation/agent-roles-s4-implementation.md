# Per-role implementer and repairer runtime (S4) — internal foundation

**Status:** Internal S4 implementation on branch
`factory/agent-roles-implementation-20261125`. It adds library runners,
persistence and deterministic tests. There is **no Core call-site wiring**, no
HTTP endpoint, no Office surface and no cutover. The current three-role product
path is unchanged. This document records what this slice implements and what
remains open; it is not acceptance evidence.

**Authority:** [ADR-0049](../architecture/decisions/ADR-0049-per-role-agents-and-operation-supervision.md),
the [agent roles contract](../contracts/agent-roles.md) §4, §6, §8, §9 and the
[agentic flow contract](../contracts/agentic-flow.md) repair rules. It does not
retire the existing Implementer route or claim S4 completion.

## Implemented in this slice

### Modules and schema

- `native/src/agent_runtime/implementation.rs` (declared by the single
  `pub mod implementation;` line at the end of `agent_runtime/mod.rs`) owns the
  `implementer` and `repairer` runners.
- `factory.change_set.v1` is a Rust-derived, provider-compatible JSON Schema over
  `ChangeSetModel`: schema, WorkUnit, exact base, candidate ordinal, optional
  parent candidate, optional repair packet, bounded file changes, declared tests
  and commands, and a bounded summary.
- The schema has no `approved`, `accepted`, `authorization`, `merge`, `deploy`,
  `tool`, `budget` or credential field. Unknown fields are rejected. Decode
  success is not acceptance.

### Implementer

`AgentRuntime::run_implementer` requires:

- an executable effective route whose code-owned definition is class
  `IMPLEMENTATION`, non-read-only, artifact-writing, structured-output and
  tool-call capable, with `IMPLEMENTATION` in its allowed and default tool packs;
- the exact admitted `implement` handoff in `DISPATCHED`, `ACCEPTED` or
  `RUNNING`, unexpired, target session, campaign and operation;
- the provisioned role principal on an `ACTIVE` session whose tool pack is
  `IMPLEMENTATION`;
- the exact session route revision, provider and model, with a verified
  structured-output/tool-call capability record;
- the exact `lease_id` and `lease_generation`, an `ACTIVE` unexpired lease, the
  same campaign, operation, WorkUnit, role, session and principal, and handoff
  paths inside the lease;
- the frozen campaign path scope (allowed and forbidden, with the parent/child
  rule);
- the exact project base commit; candidate ordinal `1` and no parent/repair
  packet;
- a non-empty frozen command allowlist for the WorkUnit;
- a bounded, read-only Core bundle containing the frozen WorkUnit, spec/inputs
  and frozen commands; a missing bundle fails closed before the provider;
- a provider response whose provider/model exactly match the effective route;
- a change set whose paths, tests, commands, base and candidate identity all
  match those Core facts.

The runner returns a validated proposal. It never transitions the handoff,
creates a candidate, records acceptance or writes a Gate decision. Tests assert
the handoff remains `DISPATCHED` and no candidate exists.

### Repairer

`AgentRuntime::run_repairer` uses the same writer path with separate
`REPAIR` role semantics and additionally requires:

- `candidate_sha` and `repair_packet_id` on the repair handoff;
- a durable repair packet derived from Core state and bound to this exact
  handoff, WorkUnit, campaign, operation and candidate;
- the current Gate outcome (`gate_decisions_current`) still
  `REPAIR_REQUIRED`; a changed Gate cancels the packet at bind and before the
  runner prompt;
- the rejected candidate has no descendant candidate (it is the tip);
- base = the rejected candidate C, candidate ordinal = C+1 and parent = C;
- repair-packet paths inside the campaign/WorkUnit/Attempt scope, handoff paths
  inside the packet, and forbidden paths merged from campaign and packet;
- fresh handoff evidence: no rejected evidence may reappear under a different
  ref but the same Core-computed SHA-256;
- a bounded read-only Core bundle with the Attempt spec, rejected-candidate
  diff, failed-check context, findings and frozen commands; a missing bundle
  fails closed before the provider;
- a single-use packet: a second handoff cannot bind it. A bound packet becomes
  `CONSUMED` only for a distinct C+1 commit/tree created after the packet, or
  terminal as `CANCELLED`/`EXPIRED`.

Implementer and Repairer routes are not interchangeable; each runner rejects the
other role's class, definition and route.

### Repair packet derivation (Core-owned)

`create_agent_repair_packet` accepts only `campaign_id` and
`rejected_candidate_id`. It derives:

- the exact candidate commit, lineage, C ordinal, C parent and C+1 ordinal;
- the current `gate_decisions_current` outcome, which must still be
  `REPAIR_REQUIRED`;
- the absence of any descendant candidate (C is the tip);
- the WorkUnit from the commit-bound failed execution-check receipt;
- the exact Attempt -> WorkGraph revision -> WorkUnit binding from
  `agent_attempt_work_units`, not the latest frozen revision;
- allowed paths as the intersection of that WorkGraph unit paths, the frozen
  Attempt spec paths and the campaign scope — never the caller's choice;
- forbidden paths from the frozen campaign scope;
- allowed commands from the failed frozen checks, verified against the frozen
  Attempt spec;
- failed-check and finding evidence references with Core-computed SHA-256 over
  their durable row content;
- the operation id from the progress checkpoint tied to the failed Attempt;
- risk/assurance from the frozen campaign facts.

New packets reject legacy `candidate_commit_sha = ''` check receipts. There is
no caller-supplied path, WorkUnit, operation, evidence ref, finding, command or
actor. The packet records `created_by = core`.

### Core validation and persistence

Migration `0101_agent_runtime_writer_leases.sql` adds:

- `agent_repair_packets`: exact rejected candidate, parent/C/C+1 ordinals,
  scope, commands, hashed evidence refs, lifecycle
  `OPEN`/`BOUND`/`CONSUMED`/`CANCELLED`/`EXPIRED`, bound handoff, expiry,
  result candidate and close audit, immutable identity and a unique bound
  handoff;
- `agent_frozen_commands`: the only commands an implementer change set may
  declare per campaign and WorkUnit, immutable and append-only;
- `agent_attempt_work_units`: the exact Attempt -> WorkGraph revision ->
  WorkUnit binding used by repair-packet derivation;
- one controlled code-owned definition correction setting
  `requires_structured_output = 1` for `implementer` and `repairer`, with the
  immutability trigger restored.

`0101` was still an unreleased branch migration and was modified in place
across review commits. No durable database in this workspace has applied an
earlier `0101` checksum; the test databases are disposable and reset. Therefore
no `0104` repair migration was required. If a durable deployment applies
`0101` before merge, it must reset that test database or receive a new additive
migration instead of rewriting the checksum.

`native/src/db/agent_runtime.rs` adds the durable operations for frozen command
scope, campaign base/scope, repair-packet derivation/binding/consume/cancel/
expiry, exact route revisions and the test-only durable repair context. Leases
now reject any path overlap with another active lease in the same
campaign/operation, not only a shared WorkUnit.

`record_role_verdict` routes `factory.change_set.v1` through the same
lease/base/candidate/path/command domain validator and revalidates the writer
session route before a `VALID` verdict is persisted.

### Route, capability and ledger behavior

- A FAILED or declared-but-unverified route is rejected before the runner or
  provider is called; the runner rechecks the current capability record.
- The runner uses the existing `AgentProvider` seam. Real use is the existing
  `GatewayAgentProvider`/`ModelGateway` and the shared call/usage ledger; tests
  use `FakeAgentProvider` and run no paid inference.
- No fallback path exists in the runner. Only the selected effective route is
  sent; every call records the effective provider/model in `role_usage`.
- Output byte bounds come from the admitted handoff `max_output_bytes` (itself
  bounded by Core facts), not a model-selected value.

## Deterministic tests

```sh
cargo fmt --all -- --check
cargo check --all-targets --features test-support
cargo clippy --all-targets --all-features --locked -- -D warnings
cargo test --lib agent_runtime::implementation --features test-support
cargo test --lib agent_ --features test-support
cargo test --test migration_agent_roles_legacy --features test-support
cargo test --test migration_agent_roles_s4 --features test-support
```

Observed on this candidate:

- 26 S4 tests passed.
- 166 agent/database runtime tests passed.
- The full library suite passed single-threaded after the S2b/S3 rebase:
  1539 passed, 4 ignored.
- 2 legacy migration upgrade tests and 1 S4 migration test passed.
- `cargo check --all-targets` and
  `cargo clippy --all-targets --all-features --locked -- -D warnings` passed.

The S4 tests cover:

- a valid implementer lease, route/session/capability, base, usage and no
  auto-acceptance;
- an expired lease, another campaign/WorkUnit/session/principal, a stale
  generation and a widened path;
- a forbidden change path, wrong candidate ordinal, wrong parent candidate,
  wrong repair packet and a command outside the frozen allowlist;
- an invalid change set with an authority field and an output exceeding
  `max_output_bytes`, each rejected after exactly one provider call;
- FAILED/unverified writer capability with zero provider calls, including the
  runner recheck after the route was constructed;
- derived repair packet fields: operation, WorkUnit, narrow paths, commands,
  base, parent, C/C+1, hashed failed-check evidence and `created_by=core`;
- a packet widened from the caller's Attempt scope is not accepted; a newer
  WorkGraph revision does not widen the Attempt-bound unit;
- the current Gate is used: base `REPAIR_REQUIRED` plus revision
  `ACCEPTED`/`BLOCKED` cannot create a packet;
- a bound packet is cancelled when the Gate changes before bind or before the
  runner;
- a candidate with a descendant cannot start a repair, and binding a packet
  after a pre-existing C+1 cancels it;
- consume rejects the same commit or tree as the rejected candidate;
- legacy unbound (`candidate_commit_sha=''`) failed checks cannot create a new
  packet;
- wrong repair candidate, same rejected evidence under a different ref, wrong
  packet and a different WorkUnit;
- the writer prompt bundle is complete for repair and missing bundles fail
  before the provider;
- bind guards for handoff path, lease expiry/generation/session, route
  revision and `VALIDATED` vs `DISPATCHED` state, with the packet left `OPEN`
  after non-Gate failures;
- packet lifecycle to `CONSUMED`, `CANCELLED` and `EXPIRED`;
- packet uniqueness per candidate and immutable identity, plus migration
  CHECK/trigger rejection;
- one active writer per path across WorkUnits and across operations in the
  same Campaign;
- Implementer and Repairer route non-interchangeability;
- an expired writer handoff rejected before the provider;
- an `ACCEPTED` handoff still runs the writer;
- strict change-set verdict validation, handoff completion only after a VALID
  verdict, and `record_role_verdict` rejecting a wrong base, wrong route
  revision or failed capability;
- closed/provider-compatible schema without authority or tool-selection fields;
- repair-packet creation refusing a non-`REPAIR_REQUIRED` candidate and a
  frozen command set that cannot be widened.

These are implementer self-tests, not independent verification, Quality Gate
acceptance, real provider inference or Office acceptance.

## Not implemented / exact gaps

- **Core call-site wiring.** No production Campaign invokes `run_implementer` or
  `run_repairer`; the existing Lead/Worker path is unchanged. `core.rs` was
  intentionally not modified by this lane. Core must also write the exact
  `agent_attempt_work_units` binding when it dispatches a WorkUnit attempt;
  until then repair-packet creation fails closed.
- **Candidate application.** The runner returns a validated change set. Applying
  it to a worktree, computing the C+1 commit/tree SHA, invalidating C evidence
  and re-running checks is not part of this slice. `consume_agent_repair_packet`
  exists for Core to call after it records C+1.
- **Repair scheduling.** A Gate `REPAIR_REQUIRED` does not yet create a repair
  packet, session, lease or handoff automatically.
- **Office.** No role/lease/repair state projection, control or browser
  acceptance exists. The Office lane owns those surfaces.
- **Scheduler/backpressure.** `max_open_handoffs`, per-path writer concurrency
  beyond the lease check and the runtime resource governor are not consumed by
  the writers.
- **Startup reconciliation.** Dispatched writer handoffs, active leases and
  bound repair packets are durable; `expire_agent_leases` and
  `expire_agent_repair_packets` exist, but Core restart scheduling is not wired.
- **Real provider run (S7).** No paid inference ran. The gateway path compiles
  and uses the existing ledger; this is not live evidence.
- **Failed-check stdout/stderr.** Current Core persists the command, exit code,
  expected exit, outcome and result SHA-256, not the raw stdout/stderr body. The
  writer bundle includes every durable field and the candidate diff; a future
  raw-log store would need its own retention/redaction policy.
- **Docs/registry.** Shared status files (`capabilities.yaml`,
  `office-parity.json`, `ROADMAP.md`) were intentionally not changed by this
  lane to avoid conflicting with the integration and Office lanes.

## Negative evidence for this slice

- The change-set schema cannot carry approval, authorization, merge, deploy,
  tool, budget or credential fields; unknown fields fail strict decode.
- A writer output cannot mark a handoff complete: no transition or candidate
  creation exists in either runner.
- A model cannot widen paths (lease/packet/campaign intersection), choose a
  command outside the frozen allowlist, change the base, reuse candidate C or
  reuse rejected evidence under another ref.
- A repair packet cannot be created from an accepted/blocked candidate, a
  candidate with a descendant, another WorkUnit, a missing or legacy-unbound
  failed check, a widened caller scope or invented evidence.
- A changed Gate cancels a bound packet and blocks the runner before the prompt.
- An Implementer route cannot run as Repairer and vice versa.
- A FAILED/unverified route performs no provider call.
- A missing writer bundle performs no provider call.
- A bound repair packet cannot remain indefinite: expiry closes it and consume
  requires a distinct C+1 commit/tree created after the packet.

## Phase 2 live integration update (2026-12-29)

The internal S4 foundation above is now wired into the live V3 Worker/Office
path used by Phase 2 UAT:

- **Core/DB repair wiring.** `POST /campaigns/{id}/repair` keeps the existing
  new-request route and adds the operator-confirmed additive `inPlace:true`
  route. `prepare_v3_repair_in_place` derives one RepairPacket from the current
  `REPAIR_REQUIRED` candidate (canonical reviewer findings are first-class
  repair evidence when no legacy failed-check/quality-receipt findings exist),
  copies the implementer V3 tool pack to the `repairer` role, binds the
  rejected Attempt/WorkUnit, creates the exact repair Attempt/run/spec and
  schedules the WorkUnit through Core. Candidate C+1 records lineage
  `[rejectedCommit]` and the RepairPacket result candidate atomically.
- **Role-aware Worker/gateway claims.** The claim/assignment role is derived
  from the exact active RepairPacket and Attempt base commit, so the Repairer
  role receives the Repairer tool pack and gateway authorization/audit while an
  implementer continues to use the implementer pack. The scheduler also writes
  the exact `agent_attempt_work_units` binding for each scheduled attempt.
- **Office.** RequestWorkspace selects new-request or in-place V3 repair;
  Campaign Agent runtime edits the V3 tool pack (local + role-filtered gateway
  tools) and issues exact-Attempt MCP tool requests. Core derives the request
  session from the latest role session or explicit `attempt:<id>` so an Owner
  grant binds the exact Worker claim path.
- **Live evidence.** `docs/evidence/office-phase2-uat-2026-12-28/phase2-inplace-repair-6da1.json`
  records the in-place V3 Repairer Attempt producing candidate
  `7ba45a49-dcf8-43fd-b94f-3873caa6ef88` (commit
  `dcaca26ee63a244899fcd6426c2104e953456387`, lineage `[174ab0d...]`) with
  deterministic Gate `ACCEPTED` after six canonical reviewers. The first live
  attempt exposed two requeue defects (operator hold resolution preserved the
  exhausted stagnation counters; requeue deleted the Worker lease and reused
  generation 1, colliding with the prior terminal provider session); both are
  fixed and covered by
  `db::lead::tests::diagnose_hold_blocks_redispatch_across_restart_until_resolved`.
  The runtime cache epoch sweep also evicted the frozen environment's per-spec
  fetch cache after a runtime restart; that is recorded as an infrastructure
  limitation in the Phase 2 report.

Remaining gaps: independent verification remains NOT_TESTED; retry of an
in-place repair whose WorkUnit already failed is not exposed (a new authorized
request is required); and a frozen environment check after a runtime restart
requires its per-spec cache to be rebuilt.
