# Reviewer fleets by role (S5) — internal foundation

**Status:** Implementer self-test on branch
`factory/agent-roles-reviewers-20261125`, rebased onto the S2b/S3/S4 integration
base `2dd2c991`. This is an internal library foundation, not a certified product
slice. It has **no Core call-site wiring, no
Core HTTP API, no Office surface and no Quality Gate consumption** yet. The
current product still uses the three model-backed roles and the existing
reviewer process; the `reviewer → SemanticReviewer` route alias is not retired
by this candidate.

**Authority:** [ADR-0049](../architecture/decisions/ADR-0049-per-role-agents-and-operation-supervision.md),
the [agent roles contract](../contracts/agent-roles.md) §4.4, §5.3, §6 and §9,
and the S5 slice in §19.1. This document records what the runtime implements and
what remains open. It is not acceptance evidence.

## Implemented in this slice

### Six frozen reviewer roles

`native/src/agent_runtime/review_fleet.rs` uses the existing frozen wire values
without remapping:

| Reviewer role | Execution role |
|---|---|
| `FUNCTIONAL` | `reviewer_functional` |
| `ARCHITECTURE` | `reviewer_architecture` |
| `CODE_QUALITY` | `reviewer_code_quality` |
| `SECURITY` | `reviewer_security` |
| `TESTING` | `reviewer_testing` |
| `OPERABILITY` | `reviewer_operability` |

`agent_handoff.rs` now validates that a per-role reviewer execution role carries
exactly the matching `reviewer_role`. A different execution role is a scope
violation, not an alias. The canonical `reviewer` role still requires an
explicit reviewer role; `semantic_reviewer` is not a seventh reviewer role.

### Fleet compilation

`FrozenReviewFleetPlan` pairs the exact frozen planner reviewer plan with the
frozen lane and assurance. Its `validate` re-derives the deterministic
`required_reviewers` floor and rejects a plan that omits any floor role, so a
caller cannot reduce the fleet; risk and candidate impact feed the lane
upstream. `ReviewFleet` stores the lane/assurance and re-derives the same floor
in `validate`, so a reduced fleet cannot bypass `compile_review_fleet`. Both the
frozen plan and the compiled fleet carry a private canonical compilation seal;
`validate` recomputes it and rejects any altered lane, assurance, plan, floor,
member, route or author with `REVIEW_FLEET_UNSEALED`. `compile_review_fleet`
then:

- requires exactly one durable, active session per required role;
- resolves each role's verified effective route and refuses a FAILED,
  declared-but-unverified or blocked capability before any provider call;
- requires a distinct `identity_id`, `principal_id` and `session_id` per role;
- allows the same provider/model across roles (independence is identity-based);
- rejects a session whose provider/model/route revision/tool pack does not match
  the verified effective route, including the current capability verification;
- loads the implementer, optional repairer, planner and Spec Manager author
  sessions and rejects a reviewer that shares any of their identities; failed,
  cancelled or expired author sessions are rejected (IDLE/COMPLETED authors are
  valid at review time);
- rejects any active write lease held by a reviewer session, identity or
  principal, including an expired-but-not-reaped `ACTIVE` lease (fail closed);
- fails closed with `REVIEWER_INDEPENDENCE_REQUIRED` for a missing, duplicate,
  reduced, remapped or self-reviewing required role.

The module contains a `ReviewFleetStaffing` input and a `review_handoff` builder
so the future Core call site can create the six exact review handoffs. The
builder validates safe allowed/forbidden paths, the output bound, the read-only
constraint and the bundle evidence; it does not invent them.

### Frozen review bundle

Review cannot be an ID-only prompt. `run_reviewer` requires a
`ReviewBundleSource` read-only Core port. The bundle contains the exact candidate
SHA/tree, diff, specification, WorkGraph and evidence content. When the candidate
belongs to a materialized WorkGraph unit, the specification text is scoped to
that unit's requirements (with an explicit `workUnitScope`) and the review
handoff binds `constraints.work_unit_id`; requirements of other units remain in
the WorkGraph but are out of scope for that candidate. If the port
cannot return a bundle, the runtime fails closed with
`REVIEW_BUNDLE_UNAVAILABLE` before any provider call. The bundle digest is
frozen into the handoff inputs; the receipt echoes it and Core revalidates it.
The prompt contains the full bundle, not just identifiers. Every bundle evidence
item must hash to its declared `sha256`; diff, spec, WorkGraph and evidence are
scanned for secret-shaped values and control characters before the prompt is
built.

The handoff output bound is applied to the provider request:
`min(route.max_output_tokens, handoff.max_output_bytes / 4)`. It is not the
global route limit.

### `factory.review_receipt.v1`

`ReviewReceipt` is a strict Rust-derived JSON Schema type with
`deny_unknown_fields`. It binds:

- campaign and operation;
- the exact reviewer role, session and principal;
- the exact candidate SHA, specification revision and WorkGraph revision;
- the frozen review bundle digest (`bundleSha256`);
- a top-level evidence list and canonical findings
  (`critical`/`blocking`/`warning`/`info`, `OPEN`/`RESOLVED`/`REFUTED`) with
  unique ids and evidence references;
- a `PASS`, `CHANGES_REQUESTED` or `NOT_TESTED` result and
  `EXECUTED`/`MOCKED`/`UNKNOWN` evidence.

Every receipt and finding evidence reference must match exactly `(ref, sha256)`
an evidence item in the durable handoff/evidence ledger; an invented SHA is
`REVIEW_RECEIPT_EVIDENCE_MISMATCH`. A `PASS` requires executed evidence, no open
finding and at least one evidence reference from the handoff's executed-evidence
list. `CHANGES_REQUESTED` requires an open finding. Every finding needs at least
one evidence reference, and finding messages are scanned for secret-shaped
values before a receipt can be valid. The receipt has no approval, merge,
deploy, lease, budget, tool-pack, scope or Gate field; authority-looking keys are
rejected with `REVIEW_RECEIPT_APPROVAL_FORBIDDEN`.

### Core-side validation

`Database::record_role_verdict` runs `validate_receipt_for_handoff` before it
stores a VALID review verdict. That check re-derives the role from the reviewer
session, compares the receipt and handoff exactly, revalidates the handoff scope
(tool pack revision, read-only, no lease, output bytes), verifies the bundle
digest and every evidence reference, verifies the session tool pack/route
revision/provider/model/capability against the effective route, verifies the role
definition is a read-only reviewer, and queries the durable campaign for author
and active write-lease conflicts (by session, identity and principal).
`validate_output_for_schema` also recognizes `factory.review_receipt.v1` so a
future caller cannot bypass receipt shape validation.

`AgentRuntime::run_reviewer` reloads the member's effective route and the active
session/role/principal/campaign/state before the provider call, and also checks
session tool pack, provider, model, route revision and verified capability. A
fleet resealed with a mutated route cannot reach the provider
(`REVIEW_FLEET_ROUTE_MISMATCH`). It then loads the frozen bundle, decodes and
validates the model output, applies the handoff output bound, records
`role_usage`, and returns the receipt without changing handoff state.
`record_review_receipt` is a separate Core step that records a VALID
`role_verdicts` row. Completing the handoff remains the existing explicit Core
transition; no model output can complete it or approve the Gate.

`AgentRuntime::aggregate_persisted_review_receipts` accepts only durable VALID
`role_verdicts` outputs for the exact six handoffs. It reloads each handoff,
verifies the output digest, and revalidates the receipt against the fleet,
handoff and evidence ledger. A missing persisted receipt remains missing; it is
never synthesized from an arbitrary struct. The result returns `ready_for_gate`
only when every required receipt passes with executed evidence. That flag is an
advisory input to the deterministic Gate; it is not `ACCEPTED`, a merge or a
deployment.

## Persistence

No new table is required for this foundation. The existing durable records bind
the fleet and receipt:

- `agent_principals` and `agent_sessions` hold the six identities, principals
  and sessions;
- `agent_handoffs` binds each review to the exact role, session, candidate,
  specification and WorkGraph revision;
- `role_verdicts` stores the validated `factory.review_receipt.v1` output;
- `agent_leases` supplies the active-writer conflict check.

Migration `0102` was reserved by the integration coordination but is **not
used** by this candidate because adding a duplicate fleet/receipt table would
create a second source of truth. The fleet policy revision is validated against
the exact current code-owned `REVIEW_FLEET_POLICY_REVISION`; a stale/unknown
revision fails closed. There is no durable per-campaign policy-revision row yet.
A durable fleet-policy revision row can be added later if Core needs to prove
the exact policy revision after restart; that would be a new, justified
migration.

## Tests run (implementer self-test)

```sh
CARGO_BUILD_JOBS=2 cargo fmt --all -- --check
CARGO_BUILD_JOBS=2 cargo check --all-targets --features test-support
CARGO_BUILD_JOBS=2 cargo clippy --all-targets --features test-support -- -D warnings
CARGO_BUILD_JOBS=2 cargo test --lib review_fleet -- --test-threads=2
CARGO_BUILD_JOBS=2 cargo test --lib agent_ -- --test-threads=2
CARGO_BUILD_JOBS=2 cargo test --test migration_agent_roles_legacy -- --test-threads=2
```

After rebasing onto the S2b/S3/S4 base `2dd2c991`, results at this candidate:
`review_fleet` 24 passed; `agent_` 191 passed; migration tests 4 passed. The full
library suite was not re-run after the rebase because the host was under high
load; the pre-rebase S5 tree passed 1496 tests with 4 ignored at eight test
threads. The pre-rebase unbounded run hit the pre-existing
`tool_gateway::tests::stdio_timeout_resets_and_kills_the_child` child-kill timing
flake; that test passes in isolation. These are implementer self-tests with fake
providers.
They are **not** independent verification, a Quality Gate decision, a real
provider run, Office acceptance or a Compose/UAT run.

The tests cover:

- all six frozen wire values and their 1:1 execution roles, including an unknown
  or `SEMANTIC_REVIEWER` value being rejected and a frozen plan round trip;
- six roles compiling with distinct identity/session/principal and the same
  verified provider/model;
- a missing required role, a reduced frozen plan and a reduced `ReviewFleet`
  failing closed with `REVIEWER_INDEPENDENCE_REQUIRED` and no provider call;
- a consistently reduced/mutated but resealed fleet failing with
  `REVIEW_FLEET_UNSEALED`;
- self-review, an active reviewer write lease and a lease on another session of
  the same identity being rejected;
- a wrong role, principal or candidate receipt being rejected before a verdict;
- an invented evidence SHA and a PASS with no evidence being rejected;
- an unavailable review bundle failing before any provider call, while the
  complete bundle is included in the fake-provider prompt path;
- the handoff output bound applied to the provider request (100 bytes → 25
  output tokens);
- tampered handoff tool-pack, read-only or output bounds rejected by
  `validate_handoff_for_fleet` and by the DB verdict guard after a direct
  persisted-handoff insert;
- a resealed fleet with a mutated route failing before the provider call;
- a reviewer session on a different provider/model/route rejected by the Core
  verdict guard;
- bundle evidence content/hash mismatch and secret/control characters in the
  diff, spec, WorkGraph or evidence rejected;
- a finding message containing a secret-shaped value rejected;
- FAILED and declared-but-unverified capabilities failing before a provider
  call with `ROLE_CAPABILITY_UNSUPPORTED` / `ROLE_CAPABILITY_UNVERIFIED`;
- a model adding `approved` or `merge` being rejected with
  `REVIEW_RECEIPT_APPROVAL_FORBIDDEN`, with no VALID verdict and the handoff
  left `DISPATCHED`;
- every required role running once through its own session and recording its own
  VALID verdict with a fake provider;
- aggregation using only persisted VALID `role_verdicts`, returning a missing
  role for a not-persisted receipt, and never producing an acceptance claim.

## Exact gaps

- **Core wiring.** `native/src/bin/core.rs` does not compile the fleet, provide a
  `ReviewBundleSource`, create the six review handoffs or call
  `run_reviewer`/`record_review_receipt`/`aggregate_persisted_review_receipts`.
  The old reviewer path remains. This slice makes no production campaign claim.
- **Office.** No six-role fleet matrix, receipts, states or browser acceptance.
  The Office lane owns that surface.
- **Gate.** The deterministic Quality Gate does not consume
  `ReviewFleetAggregate`; the existing `ReviewerReceipt` path is unchanged.
  Wiring the Gate is a later slice and remains Core-owned.
- **Alias retirement.** The `reviewer → SemanticReviewer` route alias and the
  existing reviewer process are still present. S5 cutover/removal is not
  claimed.
- **Durable fleet policy revision.** No new table stores the fleet policy
  revision; the in-memory `FrozenReviewFleetPlan` and durable handoffs are the
  current evidence.
- **Real provider (S7).** No paid inference, real credential, Compose run or UAT
  was performed.
