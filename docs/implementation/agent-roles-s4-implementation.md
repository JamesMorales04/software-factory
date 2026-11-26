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
- base = the rejected candidate C, candidate ordinal = C+1 and parent = C;
- repair-packet paths inside the campaign/WorkUnit/Attempt scope, handoff paths
  inside the packet, and forbidden paths merged from campaign and packet;
- fresh handoff evidence: no rejected evidence may reappear under a different
  ref but the same Core-computed SHA-256;
- a single-use packet: a second handoff cannot bind it. A bound packet becomes
  `CONSUMED` after C+1 is recorded, or terminal as `CANCELLED`/`EXPIRED`.

Implementer and Repairer routes are not interchangeable; each runner rejects the
other role's class, definition and route.

### Repair packet derivation (Core-owned)

`create_agent_repair_packet` accepts only `campaign_id` and
`rejected_candidate_id`. It derives:

- the exact candidate commit, lineage, C ordinal, C parent and C+1 ordinal;
- the `REPAIR_REQUIRED` Gate decision;
- the WorkUnit from the failed execution-check receipt, and verifies it against
  the highest frozen WorkGraph revision that contains it;
- allowed paths as the intersection of the WorkGraph unit paths, the frozen
  Attempt spec paths and the campaign scope — never the caller's choice;
- forbidden paths from the frozen campaign scope;
- allowed commands from the failed frozen checks, verified against the frozen
  Attempt spec;
- failed-check and finding evidence references with Core-computed SHA-256 over
  their durable row content;
- the operation id from the durable progress checkpoint for that
  campaign/WorkUnit;
- risk/assurance from the frozen campaign facts.

There is no caller-supplied path, WorkUnit, operation, evidence ref, finding,
command or actor. The packet records `created_by = core`.

### Core validation and persistence

Migration `0101_agent_runtime_writer_leases.sql` adds:

- `agent_repair_packets`: exact rejected candidate, parent/C/C+1 ordinals,
  scope, commands, hashed evidence refs, lifecycle
  `OPEN`/`BOUND`/`CONSUMED`/`CANCELLED`/`EXPIRED`, bound handoff, expiry,
  result candidate and close audit, immutable identity and a unique bound
  handoff;
- `agent_frozen_commands`: the only commands an implementer change set may
  declare per campaign and WorkUnit, immutable and append-only;
- one controlled code-owned definition correction setting
  `requires_structured_output = 1` for `implementer` and `repairer`, with the
  immutability trigger restored.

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

- 17 S4 tests passed.
- 116 agent/database runtime tests passed.
- The full library suite passed single-threaded: 1489 passed, 4 ignored.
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
- a packet widened from the caller's Attempt scope is not accepted; the packet
  only carries the WorkGraph unit paths;
- wrong repair candidate, same rejected evidence under a different ref, wrong
  packet and a different WorkUnit;
- bind guards for handoff path, lease expiry/generation/session and
  `VALIDATED` vs `DISPATCHED` state, with the packet left `OPEN` after failure;
- packet lifecycle to `CONSUMED`, `CANCELLED` and `EXPIRED`;
- packet uniqueness per candidate and immutable identity;
- one active writer per path across WorkUnits;
- Implementer and Repairer route non-interchangeability;
- an expired writer handoff rejected before the provider;
- strict change-set verdict validation, handoff completion only after a VALID
  verdict, and `record_role_verdict` rejecting a wrong base;
- closed/provider-compatible schema without authority or tool-selection fields;
- repair-packet creation refusing a non-`REPAIR_REQUIRED` candidate and a
  frozen command set that cannot be widened.

These are implementer self-tests, not independent verification, Quality Gate
acceptance, real provider inference or Office acceptance.

## Not implemented / exact gaps

- **Core call-site wiring.** No production Campaign invokes `run_implementer` or
  `run_repairer`; the existing Lead/Worker path is unchanged. `core.rs` was
  intentionally not modified by this lane.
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
- A repair packet cannot be created from an accepted candidate, another
  WorkUnit, a missing failed check, a widened caller scope or invented evidence.
- An Implementer route cannot run as Repairer and vice versa.
- A FAILED/unverified route performs no provider call.
- A bound repair packet cannot remain indefinite: expiry closes it and consume
  requires the exact C+1 lineage.
