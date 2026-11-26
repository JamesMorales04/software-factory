# Agent roles, handoffs and operation supervision contract

**Status:** Proposed — 2026-11-25. This contract defines the target for
[ADR-0049](../architecture/decisions/ADR-0049-per-role-agents-and-operation-supervision.md).
It is **not** a description of the current product and does not claim
implementation or acceptance.

**Current implementation note:** at this candidate the Rust product has three
model-backed execution roles (`Lead`, `Implementer`, `SemanticReviewer`) and
three Office routes. Planner, Semantic Triage and Spec Manager are bounded Lead
structured calls; Repairer reuses the Implementer route; Reviewer reuses the
Semantic Reviewer route; Explorer/Librarian do not have their own route. The
`factory-supervisor` executable is the deterministic Integrator, not the
`supervisor` role in this contract.

## 1. Purpose and scope

This contract makes the per-role topology testable. It specifies:

- the canonical roles, their authority, tool packs and typed outputs;
- role identity, sessions, principals and reviewer independence;
- per-role model routes and capability validation;
- the `factory.handoff.v1` envelope, its validation and lifecycle;
- the `supervisor_policy` and `agent_runtime_policy` field sets;
- persistence, Core API, Office projection and the migration/cutover rules;
- deterministic, negative and real acceptance criteria.

It applies to Core, Worker/provider adapters, the deterministic verifier and
delivery services, persistence and Factory Office. A model, skill, UI component
or project file cannot change these rules. Contradictions are a blocking
reconciliation Action; they are not resolved by choosing the permissive
interpretation.

## 2. Authority invariants

1. Core is the only authority for identity, leases, budgets, risk,
   authorization, candidate acceptance, Quality Gate decisions and external
   effects.
2. A role output is a proposal unless the role is deterministic and the
   operation is a frozen check or an authorized external effect.
3. Core mediates every interaction between roles. Roles do not call each other
   through provider sessions, shared prompts, filesystem conventions or an
   out-of-band queue.
4. A model cannot select a tool outside its compiled pack, widen allowed paths,
   create a participant, change a route, lower a risk/assurance floor, approve a
   candidate, merge, deploy or grant a lease.
5. Model output never grants authority. Structured output is decoded strictly
   and then validated against Core policy.
6. Telemetry (tokens, time, cost, retries, turns) never becomes authority or a
   productivity cap. The deterministic no-progress breaker is the automatic
   stop.
7. Configuration is explicit and revisioned. A missing value is not silently
   replaced by a code default or an environment-only route.
8. A failure is typed and fail-closed. `NOT_TESTED`, `BLOCKED`, `SKIPPED` and
   `NOT_APPLICABLE` are distinct from `PASS`.

## 3. Decision mechanisms

| Mechanism | Use | Examples |
|---|---|---|
| `DETERMINISTIC` | Mechanically observable facts, policy, authorization, arithmetic, validation, routing when unambiguous | route/assurance floors, participant compilation, lease fencing, capability checks, no-progress stop, Gate |
| `MODEL` | Open-ended semantic judgment with bounded context and a typed output | triage proposal, WorkGraph proposal, spec draft, review findings, supervisor diagnosis |
| `HYBRID` | A model proposes; Core validates and applies; independent evidence remains authoritative | triage floors + model classification, supervisor proposal + Core decision, review receipt + deterministic Gate |

Every meaningful decision in an implementation must declare one of these
mechanisms. A model judgment that informs an action must not be presented as if
it were a deterministic check.

## 4. Canonical roles

### 4.1 Model-backed roles

| Role ID | Display name | Mechanism | Authority | Tool pack | Typed output |
|---|---|---|---|---|---|
| `lead` | Lead Coordinator | `MODEL` (bounded routing; Core may skip the call when the transition is unambiguous) | Route and escalate only | `core-state-read`, `handoff-emit` | `factory.routing_decision.v1` |
| `triage` | Triage | `HYBRID` | Propose classification; Core applies floors | `intake-read`, `project-metadata-read`, `stack-inspect` | `factory.triage_decision.v1` |
| `planner` | Planner | `MODEL` | Propose a WorkGraph; Core validates and freezes | `spec-read`, `repository-read`, `stack-read` | `factory.work_graph.v1` |
| `spec_manager` | Spec Manager | `MODEL` | Propose a specification revision; Core freezes | `spec-read`, `evidence-read` | `factory.spec_draft.v1` |
| `explorer` | Explorer | `MODEL`, read-only | Propose bounded evidence | `repository-read`, `search-read` | `factory.evidence_pack.v1` |
| `librarian` | Librarian | `MODEL`, read-only | Propose ranked, sourced knowledge | `context7-read`, `source-read` | `factory.knowledge_pack.v1` |
| `implementer` | Implementer | `MODEL` | Write only inside its WorkUnit lease | `repository-read`, `repository-write`, `command-execute` | `factory.change_set.v1` |
| `repairer` | Repairer | `MODEL` | Write only inside a repair lease bound to the rejected candidate | `repository-read`, `repository-write`, `command-execute` | `factory.change_set.v1` |
| `reviewer` | Reviewer fleet | `MODEL`, read-only | Propose a verdict for one reviewer role | `repository-read`, `evidence-read`, `gate-read` | `factory.review_receipt.v1` |
| `supervisor` | Supervisor / Operation Manager | `HYBRID`, read-only | Diagnose and propose; Core decides and applies | `core-state-read`, `telemetry-read`, `handoff-read`, `finding-emit` | `factory.supervision_finding.v1` and `factory.intervention_proposal.v1` |

### 4.2 Deterministic roles

| Role ID | Display name | Authority | Tool pack | Typed output |
|---|---|---|---|---|
| `verifier` | Verifier | Execute frozen checks; return objective results | `check-execute`, `artifact-read` | `factory.verification_receipt.v1` |
| `integrator` | Integrator | Integrate exact candidates under Core policy | `git-integrate` | `factory.integration_receipt.v1` |
| `spec_publisher` | Spec Publisher | Create or update authorized issue/kanban projections | `github-issue-write`, `kanban-write` | `factory.publication_receipt.v1` |
| `delivery` | Delivery | Perform authorized PR/merge effects | `github-delivery-write` | `factory.delivery_receipt.v1` |
| `cheap_ops` | Cheap Ops interpreter | Interpret bounded output; no authority | `artifact-read` | `factory.ops_interpretation.v1` |

Deterministic roles never have a model route. They receive a typed Core job, not
a `factory.handoff.v1` model handoff. They may share the durable ledger.

### 4.3 Role names and aliases

- `Director` remains the owner-level portfolio projection in Office; it is not a
  separate model role. The `lead` role implements routing.
- `Operation Manager` is the display name of the `supervisor` role. It is a
  read-only diagnostician, not the deterministic `factory-supervisor` process.
- `SemanticReviewer` is the legacy label for `reviewer` with
  `reviewer_role=semantic`. The canonical role is `reviewer`.
- `Semantic Assessor` is not a permanent role. Intake semantics belong to
  `triage`; candidate semantics belong to a `reviewer` specialization.
- `Repairer` is distinct from `Implementer`. A repair uses the exact rejected
  candidate and a repair lease.

### 4.4 Reviewer specializations

`reviewer` requires a `reviewer_role` from the frozen plan. The initial
supported set is:

`semantic`, `security`, `architecture`, `rust`, `office`, `tests`,
`delivery_policy`, `docs`.

The set is configurable through the role registry. Core compiles the required
reviewer roles from route, assurance, risk, candidate impact and the frozen
reviewer fleet policy. A missing required role fails closed; it never silently
reduces the fleet.

## 5. Identity, sessions and independence

### 5.1 Identity model

Every model-backed role activation creates or binds:

- `role_id`: canonical role;
- `specialization`: role-specific specialization (for example reviewer role,
  language specialization or work-unit specialization);
- `identity_id`: trusted configured identity;
- `principal_id`: authenticated principal derived by Core from trusted
  configuration, never from model output;
- `session_id`: Core session record;
- `route_id` and `route_revision`: exact model route;
- `tool_pack_id` and `tool_pack_revision`;
- `context_policy_revision`;
- `lease_id` for a write role;
- `handoff_id` when the activation answers a handoff.

A session is bound to one campaign/operation and one role. A provider session
identifier is evidence, not identity authority. Reusing a provider transport
does not merge two role identities.

### 5.2 Session lifecycle

```text
PENDING -> STARTING -> ACTIVE -> IDLE -> COMPLETED
                    \-> FAILED
                    \-> CANCELLED
                    \-> EXPIRED
```

- `PENDING`: Core has the assignment but has not validated the route.
- `STARTING`: route/capability validation passed; provider session is opening.
- `ACTIVE`: the role may receive a handoff or execute its assigned task.
- `IDLE`: no active handoff; the session may be reused within its policy or
  closed.
- `COMPLETED`, `FAILED`, `CANCELLED`, `EXPIRED`: terminal for that activation.
- Core reconciles a crashed session before reuse. A stale provider session is
  not silently adopted; it is closed or fenced with a typed recovery receipt.

### 5.3 Reviewer independence

- Each required reviewer role is staffed by a distinct `identity_id`,
  `session_id` and `principal_id`.
- Same provider/model is allowed. Model diversity is recorded as a non-blocking
  observation, never as a gate.
- Core rejects a review receipt whose `principal_id`, `role_id` or
  `reviewer_role` does not match the frozen assignment.
- The reviewer must not share a write lease with the implementer/repairer.
- If any required reviewer role cannot be staffed independently, Core fails
  closed with `REVIEWER_INDEPENDENCE_REQUIRED`.
- A reviewer cannot review its own change, its own specification or its own
  plan.

## 6. Tool packs

A tool pack is a revisioned allowlist compiled by Core from the role, the
frozen plan and the deployment policy. The model receives only the names and
schemas in its pack. It cannot request an unlisted tool, add an MCP server, or
change a tool's authorization.

| Pack | Typical capabilities | Roles |
|---|---|---|
| `core-state-read` | read Core projections and frozen identities | `lead`, `supervisor` |
| `handoff-emit` | propose a typed handoff to Core | `lead` |
| `intake-read` | read request, project metadata and stack signals | `triage` |
| `spec-read` | read frozen specifications and revisions | `planner`, `spec_manager`, `implementer`, `repairer` |
| `repository-read` | bounded read/search inside the frozen repository snapshot | `planner`, `explorer`, `reviewer`, `implementer`, `repairer` |
| `repository-write` | write only inside the lease paths | `implementer`, `repairer` |
| `command-execute` | run only the frozen/allowlisted commands in the lease | `implementer`, `repairer` |
| `context7-read` | read the Core-mediated Context7 catalog/sources | `librarian` |
| `source-read` | read ranked external sources through the gateway | `librarian` |
| `evidence-read` | read candidate/evidence records | `spec_manager`, `reviewer`, `explorer` |
| `gate-read` | read deterministic Gate and check receipts | `reviewer` |
| `telemetry-read` | read bounded role/campaign telemetry | `supervisor` |
| `handoff-read` | read handoff ledger and receipts | `supervisor` |
| `finding-emit` | propose a finding/intervention | `supervisor` |
| `check-execute` | execute frozen checks | `verifier` |
| `artifact-read` | read exact artifacts/digests | `verifier`, `cheap_ops` |
| `git-integrate` | integrate exact candidates | `integrator` |
| `github-issue-write` | authorized issue projection | `spec_publisher` |
| `github-delivery-write` | authorized PR/merge effects | `delivery` |

Rules:

- Read-only roles have no repository/artifact write tool.
- The Supervisor has no write tool and no tool that mutates campaign state.
  `finding-emit` writes only a finding/proposal record through Core; it cannot
  change a campaign, candidate, lease, route or Gate.
- `repository-write` is valid only with a live, fenced lease for the exact
  WorkUnit or repair.
- `command-execute` is limited to the frozen check/allowlist; it is not a shell
  escape.
- MCP/tool access goes through the Core tool gateway
  ([ADR-0044](../architecture/decisions/ADR-0044-core-mediated-mcp-tool-gateway.md)).
  A role never gets a raw MCP server connection.
- Tool packs are revisioned. A model cannot inherit a wider pack from a previous
  session.

## 7. Per-role model routes

### 7.1 Route record

A `role_route` revision contains:

| Field | Type | Required | Rule |
|---|---|---|---|
| `route_id` | ID | yes | immutable identity |
| `role_id` | role enum | yes | canonical role |
| `display_name` | string | yes | operator label |
| `provider` | string | yes | configured provider connection |
| `model` | string | yes | advertised by the connection or an explicit tested route |
| `base_url` | string/null | no | explicit provider override; never a secret |
| `thinking` | enum | yes | `OFF`, `LOW`, `MEDIUM`, `HIGH`, `PROVIDER_DEFAULT` |
| `thinking_budget_tokens` | integer/null | no | provider-supported; explicit when used |
| `capabilities` | object | yes | declared/verified route capabilities |
| `limits` | object | yes | technical request bounds and timeouts |
| `fallback_route_id` | ID/null | no | explicit fallback route; default `null` |
| `fallback_on` | array | yes | availability/timeout/rate-limit classes; default `[]` |
| `max_fallback_attempts` | integer | yes | default `0`; capability/schema/authority errors never fallback |
| `enabled` | boolean | yes | disabled routes never dispatch |
| `is_default` | boolean | yes | exactly one enabled default per enabled role; a disabled role may have none |
| `revision` | integer | yes | monotonic; old revisions immutable |
| `created_by` | principal | yes | authenticated owner/operator |
| `created_at` | timestamp | yes | Core clock |
| `reason` | string | yes | audit rationale |
| `supersedes_revision` | integer/null | no | previous revision |

### 7.2 Capability record

```text
structured_output: boolean
tool_calls: boolean
streaming: boolean
context_window_tokens: integer
max_output_tokens: integer
reasoning: boolean
vision: boolean
provider_mode: string
transport: string
```

The route is executable for a role only when the role's required capability set
is a subset of the route's **verified** capabilities. A provider-declared
capability that Core cannot verify is not sufficient for a required capability.

### 7.3 Limits record

```text
max_input_tokens: integer
max_output_tokens: integer
request_timeout_secs: integer
tool_call_timeout_secs: integer
max_in_flight: integer
max_handoff_bytes: integer
```

These are technical request/operation bounds. They are not cumulative token,
turn, attempt, session, repair or cost allowances. Monetary authority remains in
the shared inference envelope and ledger (ADR-0034). A route or provider may
narrow a deployment ceiling; it may never widen it.

### 7.4 Validation and fail-closed behavior

Before dispatch, Core validates:

1. the role exists and is model-backed;
2. a route revision is selected explicitly (default or direct reference);
3. the route is enabled and its provider connection exists, is enabled and has
   a decryptable credential;
4. the adapter supports the role transport;
5. the model is advertised by the connection, or is an exact tested registry
   route;
6. every required capability is verified;
7. the effective input/output bounds fit the deployment ceilings and the
   role's context requirement;
8. the thinking level is supported;
9. the fallback, if any, is enabled, acyclic, capable and visible;
10. the route revision is current for the frozen plan/campaign.

A failure returns a typed blocker and performs no model call. Stable error codes:

| Code | Meaning |
|---|---|
| `ROLE_ROUTE_MISSING` | no default/direct route for the role |
| `ROLE_ROUTE_DISABLED` | selected route is disabled |
| `ROLE_ROUTE_STALE` | route revision is not the frozen/current revision |
| `ROLE_PROVIDER_UNAVAILABLE` | provider connection missing, disabled or unreadable |
| `ROLE_MODEL_UNAVAILABLE` | model is not advertised/tested |
| `ROLE_CAPABILITY_UNSUPPORTED` | required structured output/tools/context/transport missing |
| `ROLE_CONTEXT_TOO_SMALL` | effective context cannot hold the role's minimum |
| `ROLE_OUTPUT_SCHEMA_UNSUPPORTED` | provider cannot enforce the required schema |
| `ROLE_TOOL_PACK_UNSUPPORTED` | selected adapter cannot expose the required tool pack |
| `ROLE_FALLBACK_DISABLED` | fallback requested but disabled |
| `ROLE_FALLBACK_INVALID` | fallback is cyclic, disabled, incapable or stale |
| `ROLE_ROUTE_REVISION_CONFLICT` | concurrent revision change |

### 7.5 Effective route ledger

Every model call records the **effective** route and the route it attempted:

- role, specialization, identity, principal, session;
- campaign, operation, WorkUnit, handoff;
- `route_id` and `route_revision`;
- provider, model, base URL hash (never the raw secret-bearing URL), thinking;
- adapter/transport and capability snapshot hash;
- request digest, output schema and validation result;
- input/output tokens, latency and cost (telemetry);
- fallback attempt/reason, if any;
- decision reason and Core actor.

A fallback is a separate, visible event. The ledger never overwrites the
original attempt with the fallback route.

### 7.6 Fallback rule

- Default: `fallback_route_id = null` (fail closed).
- An explicit fallback is allowed only if the Owner policy enables it and the
  fallback independently satisfies the role's required capabilities.
- Fallback is considered only for availability/timeout/rate-limit classes that
  the policy lists. It is never used for capability, schema, authorization,
  scope, validation or acceptance errors.
- The ledger records both routes and the reason. Office shows the effective
  route and a fallback marker.
- A fallback route cannot be another role's route unless it is explicitly
  configured as a route for this role and passes the same validation.

### 7.7 No hidden defaults

- A code constant, environment variable or provider default may supply a
  **deployment ceiling**, never a silent role selection.
- Every effective value is displayed in Office with its source:
  `EXPLICIT`, `ROLE_DEFAULT`, `PROVIDER_DEFAULT` or `DEPLOYMENT_CEILING`.
- A read-only deployment ceiling is shown with its exact name/revision. It is
  not hidden in a log or a source file.
- A route or policy revision that would change behavior must be persisted and
  approved before the campaign that uses it starts.
- An active campaign keeps the route/policy revisions it froze. A later revision
  affects only new work unless an explicit, audited migration says otherwise.

### 7.8 Initial role policy proposal

This table is a starting point for the Owner, not a hidden default. Every value
below is persisted in a `role_route` revision and shown in Office. A deployment
may choose a different capable model; the required capabilities and the
fail-closed rules remain.

| Role | Required capabilities | Suggested thinking | Suggested context | Rationale |
|---|---|---|---|---|
| `lead` | structured output | `LOW`/`MEDIUM` | small/medium | Routing only; no specialist context |
| `triage` | structured output, tools | `MEDIUM` | medium | Intent, route, stack and ambiguity |
| `planner` | structured output, tools, long context | `HIGH` | large | WorkGraph decomposition and path constraints |
| `spec_manager` | structured output, long context | `HIGH` | large | Observable requirements and negative cases |
| `explorer` | structured output, tools | `LOW`/`MEDIUM` | medium | Bounded read-only evidence |
| `librarian` | structured output, tools, long context | `MEDIUM` | large | Ranked, sourced knowledge |
| `implementer` | structured output, tool calls, long context | `MEDIUM`/`HIGH` | large | Coding and command execution inside a lease |
| `repairer` | structured output, tool calls, long context | `HIGH` | large | Exact-candidate diagnosis and bounded repair |
| `reviewer` | structured output, long context | `HIGH` | large | Independent candidate review |
| `supervisor` | structured output | `MEDIUM` | medium | Bounded telemetry/handoff diagnosis |

A provider/model is not eligible for a role merely because it is cheaper or
faster. The capability check precedes any cost/latency preference. If the
Owner wants a cheaper Lead or a more expensive reviewer, that is a visible
route revision; it is not a prompt-only change.

## 8. Handoff contract `factory.handoff.v1`

### 8.1 Envelope

Every cross-role model request uses this envelope. Field names are literal and
case-sensitive. Unknown fields are rejected. This is an internal pre-release
schema: it follows
[ADR-0006](../architecture/decisions/ADR-0006-early-development-compatibility.md)
and changes atomically with all in-repo callers until a stable public contract
is declared.

| Field | Type | Required | Validation |
|---|---|---|---|
| `schema` | const `factory.handoff.v1` | yes | exact match |
| `handoff_id` | ID | yes | unique, immutable |
| `campaign_id` | ID | yes | existing, non-terminal campaign |
| `operation_id` | ID | yes | belongs to the campaign |
| `parent_handoff_id` | ID/null | no | earlier handoff in the same campaign; no cycle; depth within policy |
| `correlation_id` | ID | yes | stable across retries and receipts |
| `idempotency_key` | string | yes | unique for campaign/from/to/task; replay returns the prior receipt |
| `from_role` | role enum | yes | canonical role |
| `from_session_id` | ID | yes | active session owned by `from_role` and `from_principal_id` |
| `from_principal_id` | ID | yes | authenticated principal bound to the session |
| `to_role` | role enum | yes | canonical role, not equal to `from_role` |
| `to_session_id` | ID/null | no | Core assigns; if supplied it must be compatible with the role/principal |
| `task` | task enum | yes | allowed edge for the from/to pair |
| `expected_schema` | schema ID | yes | registered and matches the task |
| `inputs` | object | yes | typed references/data only; no secret or authority field; bounded bytes |
| `constraints` | object | yes | scope, risk, assurance, tool pack, read-only, lease and task constraints |
| `evidence_refs` | array | yes | durable references with SHA-256; at least one for an evidence-bearing task |
| `lease_id` | ID/null | conditional | required for `implementer`/`repairer`; forbidden for read-only roles |
| `budget` | object | yes | `{ "telemetry_only": true }`; no authority or cap |
| `context_manifest` | object | yes | artifact refs, compaction count and summary hash |
| `created_at` | timestamp | yes | Core clock |
| `expires_at` | timestamp | yes | within policy; not in the past |
| `revision` | integer | yes | 1 for a new handoff; later revisions only by Core |

Core adds an output-only `core_receipt` (validation/dispatch/completion hash and
Core identity). An agent-supplied `core_receipt` is rejected.

### 8.2 `constraints` fields

| Field | Type | Required | Rule |
|---|---|---|---|
| `allowed_paths` | array | yes | canonical relative paths; subset of the frozen spec/lease; may be empty for a non-writing role |
| `forbidden_paths` | array | no | protected paths; merged with Core policy |
| `risk` | `R0`–`R3` | yes | cannot be lower than the Core floor |
| `assurance` | enum | yes | `NONE`, `STANDARD`, `ELEVATED`, `CRITICAL`; cannot be lower than the Core floor |
| `tool_pack` | string | yes | exact revisioned pack |
| `read_only` | boolean | yes | must agree with the role |
| `work_unit_id` | ID/null | conditional | required for implementer/repairer |
| `candidate_sha` | string/null | conditional | required for repair/review of a candidate |
| `repair_packet_id` | ID/null | conditional | required for repair |
| `spec_revision` | integer/null | conditional | exact frozen revision |
| `work_graph_revision` | integer/null | conditional | exact frozen revision |
| `reviewer_role` | enum/null | conditional | required for reviewer |
| `acceptance_criteria` | array | no | references only; cannot replace the frozen spec |
| `max_output_bytes` | integer | yes | within the route/policy bound |

No field may contain `approved`, `authorized`, `accepted`, `merge`, `deploy`,
`budget_override`, `lease_override` or a raw credential. Unknown fields fail.

### 8.3 Task and schema map

| `task` | Typical producer | Target | `expected_schema` |
|---|---|---|---|
| `route` | `lead` | `triage`, `planner`, `spec_manager`, `explorer`, `librarian`, `implementer`, `repairer`, `reviewer`, `supervisor` | role output schema |
| `triage` | `lead` | `triage` | `factory.triage_decision.v1` |
| `plan` | `lead` | `planner` | `factory.work_graph.v1` |
| `specify` | `lead` | `spec_manager` | `factory.spec_draft.v1` |
| `explore` | `lead`/`planner` | `explorer` | `factory.evidence_pack.v1` |
| `research` | `lead`/`planner` | `librarian` | `factory.knowledge_pack.v1` |
| `implement` | `lead` | `implementer` | `factory.change_set.v1` |
| `repair` | `lead` | `repairer` | `factory.change_set.v1` |
| `review` | `lead` | `reviewer` | `factory.review_receipt.v1` |
| `supervise` | `lead`/Core | `supervisor` | `factory.supervision_finding.v1` or `factory.intervention_proposal.v1` |

Allowed edges are compiled by Core from this map and the frozen plan. An edge
not in the map is `HANDOFF_ROLE_EDGE_FORBIDDEN`. A role never hands off to
itself. Deterministic roles (`verifier`, `integrator`, `spec_publisher`,
`delivery`, `cheap_ops`) receive a typed Core job, not this model handoff
envelope.

A Core-originated handoff (for example a scheduled supervision check) is emitted
under the `lead` role with a Core-owned lead session/principal. Core may create
that session, but it may not impersonate another role or fabricate a model
output.

### 8.4 Validation

Core validates in this order and stops at the first failure:

1. envelope size, schema literal, required fields and unknown fields;
2. IDs, timestamps, revision and expiry;
3. campaign/operation state and terminal cancellation;
4. canonical roles, task, edge and expected schema;
5. `from_session_id` ownership by `from_role`/`from_principal_id` and active
   state;
6. `to_session_id` compatibility, if supplied;
7. lease validity, generation, fencing and one-writer rule;
8. `constraints` against the frozen spec, allowed paths, tool pack, risk,
   assurance and role authority;
9. `inputs` and `evidence_refs` size, schema and secret/authority rejection;
10. `context_manifest` references, hashes and compaction count;
11. idempotency: duplicate key returns the prior receipt; conflicting payload for
    the same key is a typed conflict;
12. capability/route validation for the target role;
13. persistence of the validation receipt and dispatch.

An agent output is decoded strictly against `expected_schema`, then validated
against the domain rules in §9. Decode success is not acceptance.

### 8.5 State machine

```text
CREATED    -> VALIDATED | REJECTED | CANCELLED | EXPIRED
VALIDATED  -> DISPATCHED | REJECTED | CANCELLED | EXPIRED
DISPATCHED -> ACCEPTED | FAILED | REJECTED | CANCELLED | EXPIRED
ACCEPTED   -> RUNNING | FAILED | REJECTED | CANCELLED | EXPIRED
RUNNING    -> COMPLETED | FAILED | CANCELLED | EXPIRED
```

- `CREATED`: producer emitted the envelope; no Core validation yet.
- `VALIDATED`: Core accepted schema/authority/lease/route.
- `DISPATCHED`: delivered to the target session.
- `ACCEPTED`: target acknowledged; no output yet.
- `RUNNING`: target is generating output.
- `COMPLETED`: Core decoded and domain-validated the output; receipt persisted.
- `FAILED`: target/transport error; a typed failure receipt exists.
- `REJECTED`: target or Core refused the handoff/output; no effect.
- `CANCELLED`: operator/campaign cancellation or policy revocation.
- `EXPIRED`: deadline passed before completion.

Only Core performs transitions. A target cannot mark itself `COMPLETED`,
`ACCEPTED` or `CANCELLED`. A retry creates a new handoff/attempt with a new
idempotency key and reservation; it never rewrites the failed handoff.

### 8.6 Error codes

| Code | Meaning |
|---|---|
| `HANDOFF_SCHEMA_INVALID` | malformed envelope or unknown field |
| `HANDOFF_ROLE_UNKNOWN` | role is not canonical |
| `HANDOFF_ROLE_EDGE_FORBIDDEN` | task/edge not allowed for the roles |
| `HANDOFF_SESSION_MISMATCH` | session does not belong to the from role/principal |
| `HANDOFF_PRINCIPAL_MISMATCH` | principal/role binding is invalid |
| `HANDOFF_LEASE_INVALID` | missing, expired, fenced or out-of-scope lease |
| `HANDOFF_SCOPE_VIOLATION` | path, tool, risk or assurance exceeds the frozen scope |
| `HANDOFF_SCHEMA_UNSUPPORTED` | expected schema is not registered for the task |
| `HANDOFF_EXPIRED` | deadline passed |
| `HANDOFF_DUPLICATE` | idempotency key already used with a different payload |
| `HANDOFF_CANCELLED` | campaign/handoff cancelled |
| `HANDOFF_OUTPUT_INVALID` | output failed strict decode or domain validation |
| `HANDOFF_OUTPUT_TRUNCATED` | measured length stop with no usable output |
| `HANDOFF_DEPTH_EXCEEDED` | parent depth exceeds policy |
| `HANDOFF_BYTES_EXCEEDED` | envelope/input/output exceeds the bound |
| `HANDOFF_CONTEXT_INVALID` | context manifest is missing, stale or has a bad hash |
| `HANDOFF_AUTHORITY_FIELD_FORBIDDEN` | an authority/credential field was supplied |

### 8.7 Example

```json
{
  "schema": "factory.handoff.v1",
  "handoff_id": "01JEXAMPLEHANDOFF0000000000",
  "campaign_id": "campaign-123",
  "operation_id": "operation-123",
  "parent_handoff_id": null,
  "correlation_id": "01JEXAMPLECORRELATION000000",
  "idempotency_key": "lead:planner:plan:campaign-123:1",
  "from_role": "lead",
  "from_session_id": "session-lead-1",
  "from_principal_id": "principal-lead",
  "to_role": "planner",
  "to_session_id": null,
  "task": "plan",
  "expected_schema": "factory.work_graph.v1",
  "inputs": {
    "spec_revision": 3,
    "stack_profile_ref": "stack-3",
    "evidence_refs": ["evidence-1"]
  },
  "constraints": {
    "allowed_paths": ["native/src/agentic.rs"],
    "risk": "R1",
    "assurance": "STANDARD",
    "tool_pack": "planner.v1",
    "read_only": true,
    "spec_revision": 3,
    "max_output_bytes": 262144
  },
  "evidence_refs": [
    {
      "ref": "evidence-1",
      "sha256": "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef"
    }
  ],
  "lease_id": null,
  "budget": {
    "telemetry_only": true
  },
  "context_manifest": {
    "artifact_refs": ["spec-3", "stack-3"],
    "compaction_count": 0,
    "summary_sha256": null
  },
  "created_at": "2026-11-25T10:00:00Z",
  "expires_at": "2026-11-25T10:15:00Z",
  "revision": 1
}
```

## 9. Typed outputs and domain validation

| Role | Schema | Core validation after decode |
|---|---|---|
| `lead` | `factory.routing_decision.v1` | next role is allowed by the state machine; no artifact authority field; reason bounded; escalation target is Owner |
| `triage` | `factory.triage_decision.v1` | request kind/route/assurance within deterministic floors; StackProfile unknowns explicit; no invented project facts |
| `planner` | `factory.work_graph.v1` | units non-empty when required; dependencies acyclic; paths inside scope; no shared write path without dependency; budget/risk valid |
| `spec_manager` | `factory.spec_draft.v1` | observable acceptance/negative cases; requirement/assertion identities; no change to the frozen objective |
| `explorer` | `factory.evidence_pack.v1` | refs resolve; hashes match; bounded; no unverified claim presented as fact |
| `librarian` | `factory.knowledge_pack.v1` | source/provenance/freshness/licence; ranked; no secret/credential |
| `implementer` | `factory.change_set.v1` | exact lease/base; paths inside lease; candidate identity; tests/commands; no self-acceptance |
| `repairer` | `factory.change_set.v1` | exact rejected candidate/RepairPacket; only allowed paths; C+1 identity; no evidence reuse |
| `reviewer` | `factory.review_receipt.v1` | exact candidate/plan/spec; reviewer role/principal; findings canonical; no approval of own work |
| `supervisor` | `factory.supervision_finding.v1` + `factory.intervention_proposal.v1` | finding evidence resolves; decision in enum; no authority field; target role valid; policy limits respected |
| `verifier` | `factory.verification_receipt.v1` | exact candidate/check identity; exit code/timeout; no model claim |
| `integrator` | `factory.integration_receipt.v1` | exact parent/result; no conflict or unverified merge |
| `spec_publisher` | `factory.publication_receipt.v1` | exact spec revision; idempotent issue/board identity |
| `delivery` | `factory.delivery_receipt.v1` | exact candidate/head/checks; authorized effect; no changed SHA |
| `cheap_ops` | `factory.ops_interpretation.v1` | bounded interpretation; no state mutation; no new acceptance |

Output schemas are versioned. Adding a field is a new schema revision; removing or
changing a field requires an explicit migration and all callers updated
atomically under ADR-0006.

## 10. Supervisor and `supervisor_policy`

### 10.1 Role boundary

The `supervisor` role:

- observes bounded campaign state, handoff ledger, attempt/repair history,
  review blockers, telemetry and no-progress signals;
- produces a `SupervisionFinding` and, when warranted, one
  `InterventionProposal`;
- proposes exactly one decision: `CONTINUE`, `RETRY`, `REPLAN`, `ESCALATE`,
  `PAUSE` or `ABORT`;
- never mutates state, writes artifacts, approves a Gate, changes a route/policy,
  grants a lease/budget, calls another role or starts another role's
  model/session;
- is event-driven, not a continuous poll;
- has its own identity/session/context/tool pack/model route;
- is independent of the Lead by identity/session/principal. A different model is
  recommended but not a guarantee.

### 10.2 Finding and proposal

`factory.supervision_finding.v1`:

```text
schema, finding_id, campaign_id, operation_id, supervisor_session_id,
trigger, category, severity, summary, evidence_refs, observed_metrics,
hypothesis, confidence, proposed_intervention_id, created_at
```

`factory.intervention_proposal.v1`:

```text
schema, proposal_id, finding_id, decision, target_role, reason,
expected_effect, risk, requires_owner, evidence_refs, expires_at,
idempotency_key, created_at
```

Core records a `SupervisionDecision`:

```text
decision_id, proposal_id, disposition, applied_transition, policy_revision,
actor, reason, created_at
```

`disposition` is `APPLIED`, `REJECTED`, `DEFERRED`, `OWNER_REQUIRED` or
`EXPIRED`. `applied_transition` names the exact Core transition, not a model
claim. Core derives `requires_owner` from `supervisor_policy`; a model-supplied
value cannot make `ESCALATE` or `ABORT` non-owner-confirmed.

### 10.3 Decision semantics

| Decision | Meaning | Core application |
|---|---|---|
| `CONTINUE` | No intervention; keep the current route/state | Records the finding; no state mutation |
| `RETRY` | Retry a typed retryable failure/attempt | Core validates retryability, lease, budget and policy; creates a new attempt/handoff with a new reservation |
| `REPLAN` | The current plan direction is wrong | Core creates a new plan revision; frozen spec is not silently changed; owner confirmation by default |
| `ESCALATE` | Owner decision is required | Core opens a bounded owner decision; no state mutation beyond a hold |
| `PAUSE` | Stop new work while preserving state | Core applies the configured pause mode; state/candidate preserved; resume is explicit |
| `ABORT` | Terminate the operation/campaign | Owner confirmation; Core cancels and fences; no acceptance claim |

`ACCEPT`, `MERGE`, `DEPLOY`, `GRANT`, `WIDEN_SCOPE` and similar decisions are not
in the enum and are rejected as `SUPERVISOR_DECISION_FORBIDDEN`.

### 10.4 `supervisor_policy` fields

All fields are persisted in a revision. A missing required field is a validation
error. The defaults below are proposed initial values, not hidden code defaults:
saving a policy persists them, Office displays them and the revision records the
author. A `PROJECT` scope requires `project_ids`; an `OPERATION` scope requires
`campaign_ids`; a `CAMPAIGN` scope may use an empty `campaign_ids` only when the
policy applies to every campaign in the deployment.

| Field | Type | Default | Rule |
|---|---|---|---|
| `revision` | integer | required | immutable |
| `enabled` | boolean | `false` | disabled means no supervisor calls |
| `display_name` | string | `Supervisor` | UI label |
| `role_route_id` | ID | required when enabled | must be a `supervisor` route |
| `role_route_revision` | integer | required when enabled | exact route revision |
| `scope` | enum | `CAMPAIGN` | `CAMPAIGN`, `OPERATION`, `PROJECT` |
| `project_ids` | array | `[]` | empty means the policy scope applies |
| `campaign_ids` | array | `[]` | empty means all in scope |
| `trigger_on_stage_transition` | boolean | `true` | event-driven stage boundary |
| `trigger_on_handoff_failure` | boolean | `true` | failed handoff |
| `trigger_on_handoff_rejection` | boolean | `true` | rejected handoff |
| `trigger_on_attempt_failure_count` | integer | `2` | `0` disables |
| `trigger_on_repeated_repair_count` | integer | `2` | same root cause repeated repair |
| `trigger_on_reviewer_block_count` | integer | `1` | blocking review finding |
| `trigger_on_no_progress_checkpoints` | integer | `2` | must not be lower than the runtime no-progress floor |
| `trigger_on_risk_change` | boolean | `true` | risk/assurance escalation |
| `trigger_on_budget_warning_percent` | integer | `80` | `0` disables; telemetry warning, not a cap |
| `trigger_on_spec_ambiguity` | boolean | `true` | typed ambiguity signal |
| `trigger_on_provider_failure_count` | integer | `3` | repeated provider failure |
| `trigger_on_cancellation` | boolean | `false` | cancellation is already terminal |
| `trigger_on_owner_message` | boolean | `true` | owner asks for diagnosis |
| `event_driven_only` | boolean | fixed `true` | no continuous polling |
| `max_triggers_per_window` | integer | `8` | per `trigger_window_secs` |
| `trigger_window_secs` | integer | `900` | rolling window |
| `cooldown_secs` | integer | `300` | minimum gap between supervisor calls |
| `max_interventions_per_campaign` | integer | `5` | hard bound; `0` disables interventions but not findings |
| `max_interventions_per_operation` | integer | `3` | hard bound |
| `max_interventions_per_window` | integer | `2` | per `intervention_window_secs` |
| `intervention_window_secs` | integer | `3600` | rolling window |
| `max_concurrent_sessions` | integer | `1` | per operation |
| `max_findings_per_intervention` | integer | `3` | bounded |
| `max_evidence_refs_per_finding` | integer | `8` | bounded |
| `max_context_bytes` | integer | `65536` | bounded input |
| `max_output_tokens` | integer | `4096` | technical bound |
| `timeout_secs` | integer | `60` | technical bound |
| `dedupe_window_secs` | integer | `600` | identical finding suppression |
| `proposal_ttl_secs` | integer | `300` | stale proposals expire |
| `apply_mode` | enum | `PROPOSAL_ONLY` | `PROPOSAL_ONLY` or `CORE_APPLIES_SAFE` |
| `auto_apply_decisions` | array | `[]` | subset of `CONTINUE`, `RETRY`, `REPLAN`, `PAUSE`; only with `CORE_APPLIES_SAFE` |
| `owner_confirmation_decisions` | array | all six | must include `ESCALATE` and `ABORT`; must include every decision not auto-applied |
| `pause_mode` | enum | `PAUSE_NEW_DISPATCH` | `PAUSE_NEW_DISPATCH`, `PAUSE_AFTER_CHECKPOINT`, `PAUSE_IMMEDIATE` |
| `pause_scope` | enum | `CAMPAIGN` | `OPERATION`, `CAMPAIGN`, `PROJECT` |
| `max_pause_secs` | integer | `3600` | no indefinite pause; expiry escalates |
| `auto_resume` | boolean | `false` | resume is explicit by default |
| `escalation_target` | enum | `OWNER` | only Owner holds reserved authority |
| `require_evidence` | boolean | fixed `true` | a finding without resolvable evidence is rejected |
| `allow_raw_prompts` | boolean | fixed `false` | no raw prompt/context leakage |
| `allow_secret_context` | boolean | fixed `false` | no credential/secret context |
| `include_telemetry` | boolean | `true` | bounded metrics |
| `include_handoff_summaries` | boolean | `true` | bounded summaries, not raw transcripts |
| `include_findings` | boolean | `true` | bounded findings |
| `redaction_profile` | enum | `STANDARD` | `STANDARD` or `STRICT` |
| `no_progress.diagnose_after_stagnant_checkpoints` | integer | `2` | must match/above the runtime value |
| `no_progress.escalate_after_unsuccessful_replans` | integer | `1` | deterministic hard stop |
| `no_progress.observation_timeout_secs` | integer | `900` | probe, not a productivity deadline |
| `no_progress.hard_stop` | enum | `ESCALATE_OWNER` | fixed; supervisor cannot reset |
| `no_progress.verified_evidence_only` | boolean | fixed `true` | only verified progress resets |
| `no_progress.max_consecutive_escalations` | integer | `2` | then Owner-required |
| `created_by` | principal | required | authenticated owner/operator |
| `created_at` | timestamp | required | Core clock |
| `reason` | string | required | audit rationale |
| `supersedes_revision` | integer/null | `null` | previous revision |

The supervisor route's fallback is configured on the exact route (§7.6), not
duplicated in this policy. It is disabled by default and must be visible with
the route revision.

### 10.5 Apply rules

- `PROPOSAL_ONLY`: Core records the finding/proposal and opens an authenticated
  owner/Lead decision surface. No transition occurs until an authorized actor
  decides. `ESCALATE` and `ABORT` always require Owner confirmation.
- `CORE_APPLIES_SAFE`: Core may apply only decisions listed in
  `auto_apply_decisions`, and only when the proposal passes evidence, policy,
  lease, budget and risk validation. `ESCALATE` and `ABORT` remain
  owner-confirmed. `REPLAN` and `PAUSE` are owner-confirmed by default.
- A proposal cannot apply twice. The idempotency key and `SupervisionDecision`
  make application idempotent.
- A stale proposal (`expires_at` passed, policy revision changed, campaign
  terminal, lease fenced) is `EXPIRED`/`REJECTED`, never applied.
- A supervisor finding is evidence, not a Gate decision. It cannot change a
  candidate's acceptance.

### 10.6 Pause, cooldown and no-progress

- `PAUSE_NEW_DISPATCH` stops new handoffs; active model/tool calls may finish
  and checkpoint.
- `PAUSE_AFTER_CHECKPOINT` stops at the next durable checkpoint; candidate and
  evidence are preserved.
- `PAUSE_IMMEDIATE` cancels active model/tool calls, fences leases and preserves
  durable state. It is used for an immediate safety stop, not routine
  replanning.
- Pause is not cancellation. Resume is explicit unless `auto_resume=true`, and
  `max_pause_secs` forces escalation.
- `cooldown_secs`, `max_interventions_*` and `dedupe_window_secs` prevent a
  supervisor loop. The supervisor cannot reset the deterministic no-progress
  counters or the campaign hard stop.
- The no-progress breaker remains global to the campaign and owned by Core. A
  supervisor `CONTINUE` cannot override an open hard stop.

## 11. `agent_runtime_policy`

This policy is a revisioned Core record. It applies to all roles unless a role
route narrows a technical bound. It does not create productivity caps.

| Field | Type | Default | Rule |
|---|---|---|---|
| `revision` | integer | required | immutable |
| `max_concurrent_agents_total` | integer | `8` | technical/resource bound |
| `max_concurrent_agents_per_project` | integer | `8` | per-project bound |
| `max_concurrent_agents_per_campaign` | integer | `8` | per-campaign bound |
| `max_concurrent_agents_per_role` | map | `{}` | per-role bound; missing means the total bound |
| `max_queued_operations` | integer | `64` | backpressure/queue bound |
| `max_concurrent_model_calls` | integer | `8` | provider/resource bound |
| `max_concurrent_tool_calls` | integer | `8` | tool/resource bound |
| `max_parallel_reviewers` | integer | `4` | read-only parallel reviewers |
| `max_concurrent_writers_per_path` | integer | fixed `1` | one writer per path/lease |
| `max_open_handoffs` | integer | `32` | backpressure bound, not a lifetime cap |
| `max_handoff_depth` | integer | `8` | parent/child depth |
| `max_handoff_bytes` | integer | `262144` | envelope/input bound |
| `max_context_bytes` | integer | `1048576` | context assembly bound |
| `context.compact_at_percent` | integer | `70` | effective-context trigger |
| `context.max_consecutive_compactions` | integer | `2` | then audited handoff |
| `context.handoff_at_stable_milestone` | boolean | `true` | stable boundary |
| `context.require_probe_after_handoff` | boolean | `true` | new session verifies |
| `model_request_timeout_secs` | integer | `60` | technical call bound |
| `tool_call_timeout_secs` | integer | `120` | technical call bound |
| `session_idle_timeout_secs` | integer | `300` | idle session close |
| `lease_ttl_secs` | integer | `900` | fencing/lease bound |
| `heartbeat_interval_secs` | integer | `15` | liveness |
| `cancel_grace_secs` | integer | `10` | graceful cancellation |
| `max_schema_repairs_per_handoff` | integer | `2` | bounded structured-output repair; new reservations |
| `max_truncation_retries_per_call` | integer | `1` | measured empty length stop only; double bound capped by technical ceiling |
| `automatic_transport_retries` | boolean | fixed `false` | every request recorded; explicit retry decision required (ADR-0034) |
| `retry_decision` | enum | `CORE_OR_OWNER` | `CORE_OR_OWNER`; no silent retry |
| `pause_mode` | enum | `PAUSE_NEW_DISPATCH` | same semantics as §10.6 |
| `cooldown_secs` | integer | `300` | dispatch cooldown after a pause |
| `no_progress.diagnose_after_stagnant_checkpoints` | integer | `2` | deterministic |
| `no_progress.escalate_after_unsuccessful_replans` | integer | `1` | deterministic hard stop |
| `no_progress.observation_timeout_secs` | integer | `900` | probe/reconcile |
| `no_progress.hard_stop` | enum | `ESCALATE_OWNER` | fixed |
| `no_progress.verified_evidence_only` | boolean | fixed `true` | only verified progress resets |
| `resource_governor.high_watermark_percent` | integer | `80` | backpressure |
| `resource_governor.low_watermark_percent` | integer | `60` | backpressure release |
| `resource_governor.max_worktrees` | integer | `8` | resource bound |
| `resource_governor.max_disk_bytes` | integer | deployment | resource bound |
| `resource_governor.max_memory_bytes` | integer | deployment | resource bound |
| `observability.record_effective_route` | boolean | fixed `true` | per call |
| `observability.record_handoffs` | boolean | fixed `true` | per handoff |
| `observability.record_tool_events` | boolean | fixed `true` | bounded/redacted |
| `observability.redact_raw_prompts` | boolean | fixed `true` | no raw prompt/reasoning |
| `observability.usage_granularity` | enum | `PER_CALL` | per-call ledger |
| `created_by` | principal | required | authenticated owner/operator |
| `created_at` | timestamp | required | Core clock |
| `reason` | string | required | audit rationale |
| `supersedes_revision` | integer/null | `null` | previous revision |

Fallback is a per-role route property (§7.6), not a global runtime default. The
runtime policy cannot create a fallback or widen one.

### 11.1 Retry semantics

- `max_schema_repairs_per_handoff` and `max_truncation_retries_per_call` are
  bounded mechanical repairs for one call. Each attempt has a new request
  digest and reservation; the failed attempt is not reused.
- `automatic_transport_retries` is fixed `false`. A transport failure is
  recorded; a retry is an explicit Core/owner/supervisor `RETRY` decision with a
  new attempt.
- A repeated identical failure does not earn progress. It advances the
  deterministic no-progress counters.
- A retry cannot widen scope, change the frozen spec, reuse a candidate or grant
  budget.

## 12. Persistence

The implementation requires new SQLx migrations after the latest applied
revision (the exact number is assigned at implementation). Proposed tables:

| Table | Purpose | Key constraints |
|---|---|---|
| `agent_roles` | canonical role registry, authority class, tool pack and output schema | unique `role_id`; revisioned |
| `role_routes` | per-role provider/model/thinking/limits/capabilities/fallback | one enabled default per role; immutable revisions; no secret |
| `agent_sessions` | role activation, principal, route, lease, context manifest, lifecycle | unique session; one role/campaign; fenced generation |
| `handoffs` | `factory.handoff.v1` envelope and state | unique `handoff_id`; unique idempotency key; FK campaign/operation |
| `handoff_receipts` | validation/dispatch/completion/rejection/cancel receipts | append-only; unique receipt per transition |
| `role_verdicts` | decoded/domain-validated role outputs | unique session/handoff/schema; output hash |
| `supervision_findings` | supervisor findings | FK session/campaign; bounded evidence |
| `intervention_proposals` | typed `CONTINUE`–`ABORT` proposals | FK finding; decision enum; TTL |
| `supervision_decisions` | Core disposition and applied transition | append-only; policy revision |
| `role_usage` | per-role/call tokens, latency, cost, outcome | telemetry only; no authority |
| `agent_runtime_policy_revisions` | runtime policy revisions | content hash; immutable |
| `supervisor_policy_revisions` | supervisor policy revisions | content hash; immutable |
| `agent_role_audit` | route/policy/session/handoff audit events | append-only |

Indexes at minimum: `role_routes(role_id, is_default, enabled)`,
`agent_sessions(campaign_id, role_id, state)`, `handoffs(campaign_id, state)`,
`handoffs(campaign_id, idempotency_key)` unique,
`supervision_findings(campaign_id, created_at)`,
`intervention_proposals(finding_id, state)` and `role_usage(session_id,
created_at)`.

Rules:

- Migrations are versioned, transactional and tested forward. A destructive
  change requires a separate migration decision; no silent data loss.
- `.sqlx` offline metadata is updated in the same delivery.
- Route/policy revisions are immutable. A change creates a new row with
  `supersedes_revision` and an audit event.
- Historical profile/route rows remain readable; they are never decoded as a
  newer schema with silent defaults.
- Secrets remain in provider settings/credential storage. `role_routes` stores a
  provider reference and a base-URL hash, never a credential.
- A backfill from the current three-role profile creates explicit route rows for
  the roles the deployment can substantiate. Any role without a substantiated
  route remains disabled/missing and fails closed; the backfill never invents a
  model or silently reuses the Lead route. The backfill is visible, audited and
  may use the same provider/model for multiple roles; it is not a hidden
  default.
- Raw prompts, private reasoning, credentials and unnecessary personal data are
  not persisted in telemetry.

## 13. Core API and Office

### 13.1 Proposed Core API

These endpoints are **proposed** and do not exist at this candidate. Exact
paths may change during implementation; the contract requires the capability,
authorization and projection semantics.

| Method | Path | Purpose |
|---|---|---|
| `GET` | `/settings/agents/roles` | list canonical roles and effective routes |
| `PUT` | `/settings/agents/roles/{role}` | create a role/route revision |
| `POST` | `/settings/agents/roles/{role}/validate` | validate provider/model/capabilities without dispatch |
| `GET` | `/settings/agents/runtime` | read the effective runtime policy |
| `PUT` | `/settings/agents/runtime` | create a runtime policy revision |
| `GET` | `/settings/agents/supervisor` | read the effective supervisor policy |
| `PUT` | `/settings/agents/supervisor` | create a supervisor policy revision |
| `GET` | `/campaigns/{id}/handoffs` | read the handoff ledger |
| `GET` | `/campaigns/{id}/supervision` | read findings, proposals and decisions |
| `POST` | `/campaigns/{id}/supervision/{proposalId}/decision` | authenticated owner/Core decision |
| `GET` | `/agents/{participantId}` | role/session identity and context manifest |
| `GET` | `/agents/{participantId}/usage` | per-role telemetry |

All mutations require an authenticated owner session, CSRF/origin checks,
exact revision guards and audit. A role cannot call these endpoints as an
authority.

### 13.2 Office surfaces

- **Execution Profiles / Agents**: a matrix with one row per canonical role and
  columns for route, provider/model, thinking, required capabilities, effective
  limits, timeout, bounded repairs, enabled/default, revision, validation state
  and source. A "use default" choice names the exact default revision.
- **Runtime policy**: concurrency, backpressure, context/compaction, model and
  tool timeouts, bounded schema/truncation repairs, retry policy (automatic
  transport retries fixed off; explicit Core/owner/supervisor retry decision),
  fallback, cancellation and no-progress.
- **Supervisor policy**: enabled, route, triggers, thresholds, intervention
  limits, cooldown, pause mode/scope, apply mode, owner-confirmation decisions,
  no-progress values and escalation target.
- **Campaign detail**: role/session graph, handoff ledger, supervision
  findings/proposals/decisions, effective routes, fallback markers, pause state
  and recovery.
- **Agent detail**: identity, principal, session, context manifest, compaction
  and handoff history, tool events, outputs, usage and decision reasons.

Configuration inventory (every item is visible; a collapsed section may hide
visual density, never the value):

| Group | Required visible fields |
|---|---|
| Role | role id, display name, mechanism, authority, tool pack and revision, output schema, enabled, revision |
| Route | provider, model, base URL (redacted/hash where secret-bearing), thinking, thinking budget, required/verified capabilities, input/output limits, request/tool timeouts, max in-flight, max handoff bytes, fallback route/conditions/attempts, enabled, default, revision, validation state |
| Runtime | total/per-project/per-campaign/per-role concurrency, queued operations, model/tool call concurrency, parallel reviewers, writers per path, open handoffs, handoff depth/bytes, context bytes, compaction threshold/consecutive limit/stable-milestone/probe, session/lease/heartbeat/cancel bounds, schema repairs, truncation retries, automatic transport retries (fixed off), retry decision, pause mode/cooldown, no-progress thresholds/hard stop, resource high/low watermarks and worktree/disk/memory bounds, observability flags/granularity, revision |
| Supervisor | enabled, route/revision, scope/project ids/campaign ids, every trigger and threshold, trigger window, cooldown, max interventions per campaign/operation/window, intervention window, max concurrent sessions, findings/evidence/context/output/timeout limits, dedupe/proposal TTL, apply mode, auto-apply decisions, owner-confirmation decisions, pause mode/scope/max duration/auto-resume, escalation target, evidence/raw-prompt/secret/telemetry/handoff/finding toggles, redaction profile, no-progress values, revision |
| Campaign | role/session graph, handoff ledger and state, findings/proposals/Core decisions, effective route and fallback markers, pause state, cancellation/recovery, owner holds |
| Agent | identity, principal, session, route revision, tool pack, context manifest, compaction count, handoff history, tool events, typed outputs, usage/latency/cost, decision reasons |

UI rules:

- Every field shows the effective value, source and revision. A collapsed
  "advanced" section may hide visual density, not the value: a summary and an
  accessible expansion must expose every field.
- A save creates a new revision with a required reason. The UI shows a diff
  against the previous revision.
- A route/capability validation failure shows the typed blocker and prevents
  start. It never auto-selects another route.
- A deployment ceiling is read-only in the UI, with its source name and value.
- No view invents state. Loading, empty, error, unauthorized, stale-revision,
  unsupported-capability, route-unavailable, supervisor-disabled,
  proposal-pending, owner-required, paused, cancelled and recovered states are
  explicit.
- Every control invokes an authenticated Core operation. A control that cannot
  act is disabled with the Core reason, not decorative.
- Credentials are never returned to the browser. Base URLs are shown in
  redacted/hash form if they contain secrets.

### 13.3 Parity gate

The capability is `CAP-069` in
[the capability registry](../product/capabilities.yaml). Its Office parity entry
is proposed and must become a `user_facing` entry with real Core APIs, routes,
component/browser tests and candidate-bound evidence before implementation is
claimed complete. The parity checker is a shape/reference gate, not acceptance.

## 14. Lifecycle, recovery and cancellation

### 14.1 Activation

1. Core compiles the `ParticipantPlan` from the frozen route, assurance,
   WorkGraph, risk, candidate impact and policy.
2. Core selects the exact role route/policy revisions and validates them.
3. Core creates/binds the identity, principal and session.
4. Core emits the handoff or deterministic job.
5. The role returns a typed output; Core decodes, domain-validates and records a
   verdict/receipt.
6. Core decides the next transition. The Lead may propose it; Core applies it.

### 14.2 Crash and restart

- On startup, Core reconciles `STARTING`/`ACTIVE` sessions and handoffs against
  provider/Worker records.
- A session that cannot be reconciled is `FAILED` with a typed recovery receipt;
  it is not silently reused.
- A handoff is idempotent by key. Replay returns the existing receipt; it does
  not duplicate a model call or effect.
- Lease/generation fencing prevents a recovered worker from writing after a new
  owner exists.
- A supervisor proposal that is stale after restart is `EXPIRED` or `REJECTED`.
- No orphan session, handoff, lease or child process may survive reconciliation.

### 14.3 Cancellation

| Trigger | Effect |
|---|---|
| Owner cancels a campaign | Core cancels open handoffs, fences leases, cancels provider sessions within the grace period, records receipts |
| Policy/authorization revoked | New dispatch stops; in-flight work follows the existing cancellation/lease rules |
| `PAUSE_IMMEDIATE` | Cancels active model/tool calls, fences leases, preserves durable state; resume is explicit |
| `ABORT` proposal | Requires Owner confirmation; cancels the operation/campaign; no acceptance |
| No-progress hard stop | Opens an owner hold; no new dispatch; does not cancel the candidate unless the owner aborts |

Cancellation is not acceptance and not a Gate outcome. A cancelled campaign
cannot produce a PASS/ACCEPTED claim.

## 15. Concurrency and resource governance

- Core is the scheduler. It enforces `max_concurrent_agents_total`,
  per-role/project bounds, `max_parallel_reviewers`,
  `max_concurrent_writers_per_path=1` and `max_open_handoffs`.
- One writer per path/lease. Independent implementers use separate WorkUnits and
  worktrees. Reviewers are read-only and may run in parallel on the exact
  candidate.
- A write path conflict is a `WorkGraph` validation failure; it is not resolved
  by optimistic merging.
- The resource governor applies CPU/memory/disk/worktree/provider backpressure.
  It does not impose a fixed campaign lifetime cap.
- Queue priority is Core-owned and audited. A model cannot reorder work or
  reserve capacity.
- A supervisor `PAUSE` stops new dispatch per its mode; it does not acquire
  scheduler authority.
- Deadlock/livelock prevention: a handoff cycle is rejected; a parent depth
  bound applies; a waiter is cancelled or escalated when its dependency is
  terminal.

## 16. No-progress and stopping

The deterministic campaign no-progress engine remains authoritative:

- only verified progress resets stagnation: candidate advancement with
  validated checks/findings/graph movement, accepted unit, resolved finding,
  validated repair;
- elapsed time, heartbeat, prose, session creation and token use do not earn
  progress;
- replayed/duplicate outcomes earn nothing;
- `diagnose_after_stagnant_checkpoints` and
  `escalate_after_unsuccessful_replans` are explicit and visible;
- the hard stop is an owner escalation/hold, not an automatic acceptance;
- the supervisor may diagnose and propose `REPLAN`/`PAUSE`/`ESCALATE`, but
  cannot reset counters or override the hard stop;
- a `CONTINUE` proposal cannot clear a hold; only a verified change or an
  authenticated owner decision can.

## 17. Observability

Core records, per role and per handoff:

- role/specialization, identity, principal, session and campaign/operation;
- route revision, effective provider/model, thinking, adapter and capability
  hash;
- handoff ID/parent/correlation/idempotency, state and validation result;
- output schema, output hash, domain validation and verdict;
- tool pack revision and bounded/redacted tool events;
- tokens, latency, cost and outcome (telemetry only);
- supervisor trigger, finding, proposal, decision and applied transition;
- cancellation, pause, recovery, fallback and no-progress events;
- decision reasons and Core actor.

Never recorded in telemetry: raw prompts, private reasoning, credentials,
unredacted environment variables, source bodies beyond bounded evidence refs or
unnecessary personal data. Office reads Core projections; it does not infer
missing state.

## 18. Security and privacy

- Role sessions use the provider credential boundary; credentials never enter a
  role context or Office response.
- Tool packs and the Core tool gateway enforce authorization. A role cannot open
  a raw MCP connection, host socket or arbitrary network path.
- Handoff inputs/constraints are untrusted; strict schema and domain validation
  apply. Prompt injection in repository/knowledge content is untrusted data, not
  authority.
- The supervisor sees bounded summaries and telemetry, never secrets or raw
  prompts.
- A model cannot change its route, capabilities, tool pack, lease, risk,
  assurance, budget or acceptance.
- Reviewer independence and self-review rejection are security properties.
- TRUSTED_LOCAL is not isolation. No per-role topology claim changes the
  SEC-01-ISOLATED scope
  ([ADR-0035](../architecture/decisions/ADR-0035-sec01-accepted-risk-scope.md)).

## 19. Migration and cutover

### 19.1 Slices

| Slice | Scope | Cutover evidence required |
|---|---|---|
| **S1** | Contract, role registry, route/runtime/supervisor policy persistence, capability validation, effective-route ledger, Office matrix skeleton | Migration/backfill; missing/incompatible route fails closed; no behavior change to existing campaigns; current three routes backfilled as explicit revisions |
| **S2** | `triage`, `planner`, `spec_manager` become independent agents; Lead becomes pure coordinator; retire bounded Lead planning/specification calls | No Lead call site produces triage/WorkGraph/spec; each role has its own session/route/output; old path returns no artifact; negative inventory |
| **S2.5** | `supervisor` role, findings/proposals/decisions, policy, Office supervision panel, no-progress integration | Supervisor cannot mutate; limits/cooldown/pause tested; Core applies/rejects; owner confirmation for ESCALATE/ABORT |
| **S3** | `explorer` and `librarian` independent read-only agents with evidence/knowledge packs and allowlists | Read-only proof; source/provenance/freshness; no write path; old discovery path retired |
| **S4** | `implementer` and `repairer` per WorkUnit/repair lease; retire Repairer→Implementer route alias | One writer per path; exact candidate/repair packet; old alias absent; crash/cancel tests |
| **S5** | Reviewer fleets by role/identity; retire Reviewer→SemanticReviewer alias | Distinct principals; same-model independence; missing role fails closed; fleet aggregation |
| **S6** | Office completion, parity, docs, negative evidence, removal of the three-route-only surface | Every role/field/state exercised; no dead route/API/type; browser evidence |
| **S7** | Real authorized provider run across the topology | Real test/independent verification; no mock-only claim |

The order is deliberate: Triage/Planner/Spec Manager first, then the Supervisor,
then discovery, then implementation/repair, then reviewer fleets. A later slice
may start only when the previous slice's cutover evidence is complete, unless the
Owner explicitly authorizes a different sequence.

### 19.2 Cutover rules

- Each slice is atomic: Core code, migration, `.sqlx`, tests, Office, docs,
  parity and evidence in one candidate.
- Quiesce active campaigns before a schema/route cutover. Frozen campaigns keep
  their exact revisions; new campaigns use the new registry.
- Backfill existing three-role profiles into explicit route revisions. The
  backfill is visible and audited. No role is left with an implicit default.
- No dual active implementation after a slice's cutover. A temporary
  compatibility window is allowed only inside the slice and is removed before
  the slice is complete.
- No feature flag may keep both the old Lead structured path and the new role
  agents active indefinitely.
- API/type changes are breaking and update all in-repo callers atomically
  (ADR-0006). Historical rows remain readable; they are not silently decoded as
  the new schema.
- Remove dead routes, deep links, types, fields, tests, docs, capability claims
  and evidence references. Follow the
  [feature-removal skill](../../.agents/skills/feature-removal/SKILL.md).

### 19.3 Negative evidence for the retired path

Every cutover produces candidate-bound negative evidence:

1. **Lead purity:** no `lead` call site produces `factory.work_graph.v1`,
   `factory.spec_draft.v1`, `factory.triage_decision.v1`,
   `factory.change_set.v1` or `factory.review_receipt.v1`; a test proves the Lead
   output schema cannot be widened.
2. **Route aliases:** no `repairer → implementer` or
   `reviewer → semantic_reviewer` route alias remains; a load/test proves the old
   alias is absent.
3. **Three-role-only UI:** no Execution Profiles surface offers only Lead,
   Implementer and Semantic Reviewer; the role matrix includes every canonical
   role or explicitly marks a role unavailable with a Core reason.
4. **No silent fallback:** an unavailable/incapable default route fails with the
   typed blocker and no provider call; a fallback test proves the original route
   is recorded.
5. **No hidden defaults:** a missing route/policy field fails validation; Office
   shows the source/revision; an environment-only value is displayed as a
   deployment ceiling.
6. **No dead routes:** route inventory, parity check and a 404/negative browser
   test for removed surfaces.
7. **No authority leak:** handoff authority/credential fields are rejected;
   supervisor output cannot mutate; a model cannot select an unlisted tool.
8. **Reviewer independence:** same model with distinct principals passes; same
   principal/role is rejected; a missing required role fails closed.

The evidence must be produced by the Core lane/verifier, not by this
documentation. A docs-only change cannot satisfy these checks.

## 20. Acceptance criteria

### 20.1 Deterministic

- Role registry and route validation: every model-backed role has an exact
  route; missing/disabled/stale/incapable routes fail closed; no silent
  substitution.
- Handoff: valid/invalid schema, unknown fields, authority fields, role edges,
  session/principal mismatch, lease fencing, path/risk/assurance scope, size,
  expiry, duplicate/replay and corruption.
- Lead purity: no planning/spec/implementation/review output; routing only.
- Supervisor: read-only tools; one decision; finding evidence; Core
  applies/rejects; `ESCALATE`/`ABORT` owner-confirmed; max interventions,
  cooldown, dedupe, pause modes, no-progress hard stop.
- Independence: same model/different principal accepted; same principal/role
  rejected; missing reviewer role fails closed.
- Concurrency: one writer/path; parallel reviewers; queue bounds; handoff depth;
  no deadlock/cycle.
- Cancellation/recovery: operator cancel, policy revoke, immediate pause,
  provider crash, Core restart, lease fencing, no orphan session/handoff.
- Persistence: revisions immutable; backfill explicit; replay idempotent;
  `.sqlx` metadata current.
- Office component tests: every field/state/control; no hidden value; unsupported
  route disables start; every action calls Core.

### 20.2 Real

- A real authorized campaign uses at least `lead`, `triage`, `planner`,
  `spec_manager`, `implementer`/`repairer`, `reviewer` and `supervisor` in
  distinct identities/sessions, with at least two different routes and one
  same-model independent reviewer pair.
- The supervisor detects a seeded loop/wrong-direction repair, proposes an
  intervention, and Core applies or escalates it without granting authority.
- A route/capability failure is shown and fails closed; no fallback is silently
  used.
- Office browser journey at 1440, 834 and 390 px in EN and ES covers loading,
  empty, error, unauthorized, stale revision, unsupported capability, proposal
  pending, owner required, paused, cancelled and recovered states.
- Independent verification and the deterministic Quality Gate remain the
  acceptance authority. This contract is not acceptance evidence.

### 20.3 Negative

- The old Lead planning/specification path is absent after cutover.
- The three-role-only UI and role-to-route aliases are absent.
- No hidden default, silent fallback, dead route, decorative action or
  model-granted authority remains.
- A reviewer cannot approve its own work; a supervisor cannot mutate state.

## 21. References

- [ADR-0037](../architecture/decisions/ADR-0037-agent-topology-context-and-composition.md)
- [ADR-0033](../architecture/decisions/ADR-0033-provider-agnostic-review-and-bounded-autonomy.md)
- [ADR-0034](../architecture/decisions/ADR-0034-model-capability-telemetry-and-agent-scope.md)
- [ADR-0038](../architecture/decisions/ADR-0038-owner-charter-and-delegated-autonomy.md)
- [ADR-0044](../architecture/decisions/ADR-0044-core-mediated-mcp-tool-gateway.md)
- [ADR-0049](../architecture/decisions/ADR-0049-per-role-agents-and-operation-supervision.md)
- [Agentic flow contract](agentic-flow.md)
- [Office parity matrix](../product/office-parity.json)
- [Capability registry](../product/capabilities.yaml)
