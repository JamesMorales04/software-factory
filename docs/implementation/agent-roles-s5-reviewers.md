# Reviewer fleets by role (S5) — internal foundation

**Status:** Implementer self-test on branch
`factory/agent-roles-reviewers-20261125`. This is an internal library
foundation, not a certified product slice. It has **no Core call-site wiring, no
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
upstream. `compile_review_fleet` then:

- requires exactly one durable, active session per required role;
- resolves each role's verified effective route and refuses a FAILED,
  declared-but-unverified or blocked capability before any provider call;
- requires a distinct `identity_id`, `principal_id` and `session_id` per role;
- allows the same provider/model across roles (independence is identity-based);
- rejects a session whose provider/model/route revision/tool pack does not match
  the verified effective route;
- loads the implementer, optional repairer, planner and Spec Manager author
  sessions and rejects a reviewer that shares any of their identities;
- rejects any active write lease held by a reviewer session or principal;
- fails closed with `REVIEWER_INDEPENDENCE_REQUIRED` for a missing, duplicate,
  reduced, remapped or self-reviewing required role.

The module contains a `ReviewFleetStaffing` input and a `review_handoff` builder
so the future Core call site can create the six exact review handoffs. The
builder still requires Core-owned frozen risk, assurance, paths, evidence and
output bounds; it does not invent them.

### `factory.review_receipt.v1`

`ReviewReceipt` is a strict Rust-derived JSON Schema type with
`deny_unknown_fields`. It binds:

- campaign and operation;
- the exact reviewer role, session and principal;
- the exact candidate SHA, specification revision and WorkGraph revision;
- canonical findings (`critical`/`blocking`/`warning`/`info`,
  `OPEN`/`RESOLVED`/`REFUTED`) with unique ids and evidence references;
- a `PASS`, `CHANGES_REQUESTED` or `NOT_TESTED` result and
  `EXECUTED`/`MOCKED`/`UNKNOWN` evidence.

A `PASS` requires executed evidence and no open finding.
`CHANGES_REQUESTED` requires an open finding. Every finding needs at least one
SHA-256 evidence reference. The receipt has no approval, merge, deploy, lease,
budget, tool-pack, scope or Gate field; authority-looking keys are rejected with
`REVIEW_RECEIPT_APPROVAL_FORBIDDEN`.

### Core-side validation

`Database::record_role_verdict` runs `validate_receipt_for_handoff` before it
stores a VALID review verdict. That check re-derives the role from the reviewer
session, compares the receipt and handoff exactly, verifies the role definition
is a read-only reviewer, and queries the durable campaign for author and active
write-lease conflicts. `validate_output_for_schema` also recognizes
`factory.review_receipt.v1` so a future caller cannot bypass receipt shape
validation.

`AgentRuntime::run_reviewer` decodes and validates the model output, records
`role_usage`, and returns the receipt without changing handoff state.
`record_review_receipt` is a separate Core step that records a VALID
`role_verdicts` row. Completing the handoff remains the existing explicit Core
transition; no model output can complete it or approve the Gate.

`aggregate_review_receipts` requires exactly one receipt per required role,
rejects duplicate receipt ids/roles and roles outside the frozen plan, and
returns `ready_for_gate` only when every required receipt passes with executed
evidence. That flag is an advisory input to the deterministic Gate; it is not
`ACCEPTED`, a merge or a deployment.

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
create a second source of truth. A durable fleet-policy revision row can be added
later if Core needs to prove the exact policy revision after restart; that would
be a new, justified migration.

## Tests run (implementer self-test)

```sh
cargo fmt --all -- --check
cargo check --all-targets --features test-support
cargo clippy --all-targets --features test-support -- -D warnings
cargo test --lib review_fleet
cargo test --lib agent_
cargo test --lib
cargo test --test migration_agent_roles_legacy
```

Results at this candidate: `review_fleet` 13 passed; `agent_` 113 passed;
full library suite 1485 passed and 4 ignored; migration tests 2 passed. These are
implementer self-tests with fake providers.
They are **not** independent verification, a Quality Gate decision, a real
provider run, Office acceptance or a Compose/UAT run.

The tests cover:

- all six frozen wire values and their 1:1 execution roles, including an unknown
  or `SEMANTIC_REVIEWER` value being rejected and a frozen plan round trip;
- six roles compiling with distinct identity/session/principal and the same
  verified provider/model;
- a missing required role and a reduced frozen plan failing closed with
  `REVIEWER_INDEPENDENCE_REQUIRED` and no provider call;
- self-review and an active reviewer write lease being rejected;
- a wrong role, principal or candidate receipt being rejected before a verdict;
- FAILED and declared-but-unverified capabilities failing before a provider
  call with `ROLE_CAPABILITY_UNSUPPORTED` / `ROLE_CAPABILITY_UNVERIFIED`;
- a model adding `approved` or `merge` being rejected with
  `REVIEW_RECEIPT_APPROVAL_FORBIDDEN`, with no VALID verdict and the handoff
  left `DISPATCHED`;
- every required role running once through its own session and recording its own
  VALID verdict with a fake provider;
- aggregation requiring every required role, rejecting duplicate roles/receipts
  and roles outside the frozen plan, and never producing an acceptance claim.

## Exact gaps

- **Core wiring.** `native/src/bin/core.rs` does not compile the fleet, create
  the six review handoffs or call `run_reviewer`/`record_review_receipt`. The
  old reviewer path remains. This slice makes no production campaign claim.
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
