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
  `IMPLEMENTATION`, non-read-only, artifact-writing and bound to the
  `IMPLEMENTATION` tool pack;
- the exact admitted `implement` handoff, target session, campaign and
  operation;
- the provisioned role principal on an `ACTIVE` session;
- the exact `lease_id` and `lease_generation`, an `ACTIVE` unexpired lease, the
  same campaign, operation, WorkUnit, role, session and principal, and handoff
  paths inside the lease;
- the frozen campaign path scope (allowed and forbidden, with the parent/child
  rule);
- the exact project base commit; candidate ordinal `1` and no parent/repair
  packet;
- a non-empty frozen command allowlist for the WorkUnit;
- a change set whose paths, tests, commands, base and candidate identity all
  match those Core facts.

The runner returns a validated proposal. It never transitions the handoff,
creates a candidate, records acceptance or writes a Gate decision. Tests assert
the handoff remains `DISPATCHED` and no candidate exists.

### Repairer

`AgentRuntime::run_repairer` uses the same writer path with separate
`REPAIR` role semantics and additionally requires:

- `candidate_sha` and `repair_packet_id` on the repair handoff;
- a durable repair packet bound to this exact handoff, WorkUnit, campaign,
  operation and candidate;
- the candidate's Gate outcome to have been `REPAIR_REQUIRED` when the packet
  was created;
- base = the rejected candidate C, candidate ordinal = C+1 and parent = C;
- repair-packet paths inside the campaign scope, handoff paths inside the
  packet, and forbidden paths merged from campaign and packet;
- fresh handoff evidence: no reference from the packet's rejected-evidence set
  may be reused;
- a single-use packet: a second handoff cannot bind it.

Implementer and Repairer routes are not interchangeable; each runner rejects the
other role's class and route.

### Core validation and persistence

Migration `0101_agent_runtime_writer_leases.sql` adds:

- `agent_repair_packets`: exact rejected candidate, C/C+1 ordinals, risk,
  assurance, allowed/forbidden paths, rejected evidence, failed checks,
  findings, `OPEN`/`BOUND`/`CONSUMED`/`CANCELLED`, immutable identity and a
  unique bound handoff;
- `agent_frozen_commands`: the only commands a writer change set may declare per
  campaign and WorkUnit, immutable and append-only.

`native/src/db/agent_runtime.rs` adds the durable operations for frozen command
scope, campaign base/scope, repair-packet creation and one-time binding.
`record_role_verdict` now routes `factory.change_set.v1` through the same
lease/base/candidate/path/command domain validator before a `VALID` verdict is
persisted, so a handoff cannot complete with a stale or widened change set.

### Route, capability and ledger behavior

- A FAILED or declared-but-unverified route is rejected by
  `ExecutableAgentRoute::from_view` before the runner or provider is called.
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
cargo check --lib --features test-support
cargo clippy --lib --all-targets --features test-support -- -D warnings
cargo test --lib agent_runtime::implementation --features test-support
cargo test --lib agent_ --features test-support
cargo test --test migration_agent_roles_legacy --features test-support
cargo test --test migration_agent_roles_s4 --features test-support
```

Observed on this candidate:

- 11 S4 tests passed.
- 109 agent/database runtime tests passed.
- 2 legacy migration upgrade tests and 1 S4 migration test passed.
- The full library suite passed: 1483 passed, 4 ignored.
- `cargo check --all-targets`, `cargo fmt --all -- --check` and
  `cargo clippy --all-targets --all-features --locked -- -D warnings` passed.

The S4 tests cover:

- a valid implementer lease, base, route, usage and no auto-acceptance;
- an expired lease, another campaign/WorkUnit/session/principal, a stale
  generation and a widened path;
- a forbidden change path, wrong candidate ordinal, wrong parent candidate,
  wrong repair packet and a command outside the frozen allowlist;
- an invalid change set with an authority field and an output exceeding
  `max_output_bytes`, each rejected after exactly one provider call;
- FAILED/unverified writer capability with zero provider calls;
- a valid repair from C to C+1, single-use packet binding and unchanged
  candidate count;
- wrong repair candidate, reused rejected evidence and mismatched packet;
- Implementer and Repairer route non-interchangeability;
- strict change-set verdict validation, handoff completion only after a VALID
  verdict, and `record_role_verdict` rejecting a wrong base;
- closed/provider-compatible schema without authority or tool-selection fields;
- repair-packet creation refusing a non-`REPAIR_REQUIRED` candidate and a
  WorkUnit without frozen commands.

These are implementer self-tests, not independent verification, Quality Gate
acceptance, real provider inference or Office acceptance.

## Not implemented / exact gaps

- **Core call-site wiring.** No production Campaign invokes `run_implementer` or
  `run_repairer`; the existing Lead/Worker path is unchanged. `core.rs` was
  intentionally not modified by this lane.
- **Candidate application.** The runner returns a validated change set. Applying
  it to a worktree, computing the C+1 commit/tree SHA, invalidating C evidence
  and re-running checks is not part of this slice.
- **Repair scheduling.** A Gate `REPAIR_REQUIRED` does not yet create a repair
  packet, session, lease or handoff automatically.
- **Office.** No role/lease/repair state projection, control or browser
  acceptance exists. The Office lane owns those surfaces.
- **Scheduler/backpressure.** `max_open_handoffs`, per-path writer concurrency
  and the runtime resource governor are not consumed by the writers.
- **Startup reconciliation.** Dispatched writer handoffs and active leases are
  durable, but restart reconciliation is not wired.
- **Real provider run (S7).** No paid inference ran. The gateway path compiles
  and uses the existing ledger; this is not live evidence.
- **Role definition flag gap.** The seeded `implementer`/`repairer` definition
  has `requires_structured_output=0`, so route validation does not itself force
  provider structured output. The S4 runner always decodes the strict change-set
  schema, so an unusable structured response fails closed, but the role
  definition should be reconciled in a later definition revision.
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
  reuse rejected evidence.
- An Implementer route cannot run as Repairer and vice versa.
- A FAILED/unverified route performs no provider call.
