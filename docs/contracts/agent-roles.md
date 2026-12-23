# Agent roles, handoffs and operation supervision contract

**Status:** Proposed — 2026-11-25. This contract defines the target for
[ADR-0049](../architecture/decisions/ADR-0049-per-role-agents-and-operation-supervision.md).
It is **not** a description of the current product and does not claim
implementation or acceptance.

**Current implementation note:** at this candidate the Rust product's
production execution path still has exactly three model-backed roles (`Lead`,
`Implementer`, `SemanticReviewer`) and Office exposes one configured route for
each. Planner, Semantic Triage and Spec Manager are still bounded Lead
structured calls in `bin/core.rs`; Repairer reuses the Implementer route;
Reviewer reuses the Semantic Reviewer route; Explorer/Librarian do not have their
own route. The `factory-supervisor` executable is the sandbox Supervisor process
(runtime infrastructure), not the `supervisor` role in this contract.

**W8 update (ADR-0051):** the existing `planner` agent-role route is now wired
for the bounded objective ↔ `PlanSummary`/`PLAN` consistency review on intake
requests (`POST/GET /agentic/requests/{id}/plan-consistency-review`). The review
is advisory structured evidence; no `PlanCritic` role or new model-backed role
was added. See [plan consistency review](plan-consistency-review.md). This does
not claim the full S2–S7 role topology is wired into Production Campaigns.

An **internal-only S2 runtime foundation** now exists in
`native/src/agent_handoff.rs`, `native/src/agent_runtime/` and
`native/src/db/agent_runtime.rs`: the full `factory.handoff.v1` envelope and
ledger, a pure Lead routing state machine, independent Triage/Planner/Spec
Manager/Supervisor runners, effective-route capability checks, role usage and
supervisor findings/proposals/decisions. S2b adds a real Core call site:
Campaign start/authorization freezes facts and activates role sessions, an
authenticated Core endpoint prepares a started Campaign through
Triage → Lead → Planner → Spec Manager, and the scheduler, cancellation,
reconciliation and stage-transition supervision paths are wired. The
autonomous intake cutover is **not** complete; intake still authors the plan and
spec it reviews and the old path remains live. S6 adds a Factory Office Campaign
runtime surface (preparation, facts, role sessions, leases, handoff ledger,
supervision and per-role usage) over the S2b endpoints. Its browser evidence is
fixture-core implementer self-test; no real Core Campaign, real preparation,
provider run or independent acceptance is claimed. See
[agent roles S2 runtime](../implementation/agent-roles-s2-runtime.md) and
[S6 Office surface](../implementation/agent-roles-s2b-office.md). No
user-facing capability is claimed complete.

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
| `implementer` | Implementer | `MODEL` | Write only inside its WorkUnit lease | `spec-read`, `repository-read`, `repository-write`, `command-execute` | `factory.change_set.v1` |
| `repairer` | Repairer | `MODEL` | Write only inside a repair lease bound to the rejected candidate | `spec-read`, `repository-read`, `repository-write`, `command-execute` | `factory.change_set.v1` |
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
a `factory.handoff.v1` model handoff. They may share the durable ledger. The
`integrator` role is a deterministic integration responsibility, not the
`factory-supervisor` sandbox process; the latter is runtime infrastructure.

### 4.3 Role names and aliases

- `Director` remains the owner-level portfolio projection in Office; it is not a
  separate model role. The `lead` role implements routing.
- `Operation Manager` is the display name of the `supervisor` role. It is a
  read-only diagnostician, not the `factory-supervisor` sandbox process.
- `SemanticReviewer` is the current execution role/route that funds reviewer
  model calls. It is **not** a reviewer specialization and not a canonical
  `reviewer_role`; it remains a migration route until per-role reviewer sessions
  replace it.
- `Semantic Assessor` is not a permanent role. Intake semantics belong to
  `triage`; candidate semantics belong to the `reviewer` role with one of the
  six frozen reviewer roles.
- `Repairer` is distinct from `Implementer`. A repair uses the exact rejected
  candidate and a repair lease.

### 4.4 Reviewer roles

`reviewer` requires a `reviewer_role` from the frozen plan. The initial set is
the **existing** reviewer enum, preserved as the exact wire values:

| Wire value | Target display name |
|---|---|
| `FUNCTIONAL` | Functional |
| `ARCHITECTURE` | Architecture |
| `CODE_QUALITY` | Code Quality |
| `SECURITY` | Security |
| `TESTING` | Testing |
| `OPERABILITY` | Operability |

`SemanticReviewer` is an execution role/route, not a seventh reviewer role.
The set may expand only through a new code-owned role-definition revision; the
Owner configuration cannot add or rename a reviewer role. Core compiles required
reviewer roles from route, assurance, risk, candidate impact and the frozen
reviewer fleet policy. A missing required role fails closed; it never silently
reduces the fleet. A frozen plan migrates each reviewer role 1:1 by its exact
wire value. An unknown or removed reviewer role is rejected, not remapped or
dropped. A migration test must prove every one of the six roles survives a
frozen-plan decode/encode round trip.

## 5. Identity, sessions and independence

### 5.1 Identity model

Every model-backed role activation creates or binds:

- `role_id`: canonical role;
- `role_definition_revision`: exact code-owned authority/tool-pack/output-schema
  revision;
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

A role principal is a dedicated service principal provisioned for that
role/identity and persisted by Core. It is never the authenticated human
Owner/operator principal, and the Owner cannot act as a role principal. The
Owner authorizes configuration; the role acts only through its provisioned
principal.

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
| `intake-read` | read request intake | `triage` |
| `project-metadata-read` | read registered Project metadata and frozen identity | `triage` |
| `stack-inspect` | inspect deterministic stack signals | `triage` |
| `stack-read` | read the frozen StackProfile | `planner` |
| `spec-read` | read frozen specifications and revisions | `planner`, `spec_manager`, `implementer`, `repairer` |
| `repository-read` | bounded read/search inside the frozen repository snapshot | `planner`, `explorer`, `reviewer`, `implementer`, `repairer` |
| `search-read` | bounded repository search results | `explorer` |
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
| `kanban-write` | authorized kanban projection | `spec_publisher` |
| `github-delivery-write` | authorized PR/merge effects | `delivery` |

Rules:

- Read-only roles have no repository/artifact write tool. A read-only tool pack
  (`read_file`, `list_dir`, `grep`) is valid without `write_file`; mutating
  workspace tools (`write_file`, `patch_file`, `delete_file`, `rename_file`)
  require write scope and exact grants.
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
- This table is the **single source** for pack names. Every role table, handoff
  edge and API/UI inventory must use only the packs defined here.
- `handoff-emit` belongs to the Lead (and Core-owned Lead sessions). The Planner
  returns a WorkGraph to Core and is not a handoff producer; only Lead/Core emit
  `explore` and `research` tasks.
- A deterministic role→edge→pack consistency test must prove that every target
  role has a pack for every task it can receive, every cited pack is defined,
  and no role can emit a handoff without `handoff-emit`.

### 6.1 Tool acquisition and temporary grants

[ADR-0050](../architecture/decisions/ADR-0050-tool-acquisition-and-temporary-grants.md)
defines how a pack tool and a missing tool become executable. A pack lists
requested names; it is not a grant.

- **Policy.** Core persists revisioned `agent_tool_grant_policy_revisions` for
  the deployment and optional Campaign scope. The default auto-grants
  `READ_REPOSITORY`, `WRITE_SCOPED`, `EXECUTE_FROZEN`, `MCP_READONLY`,
  `NEW_MCP_SERVER` and `EXTERNAL_SIDE_EFFECT`; `NETWORK`, `SECRETS` and
  `EXECUTE_ARBITRARY` are Owner-granted. `EXECUTE_ARBITRARY` is temporarily
  Owner-gated because the Worker exposes no `exec` transport yet; it must not be
  announced as auto-grantable. Class sets are disjoint, exhaustive and explicit.
  `source_manifest` records whether each field is the seeded default or an Owner
  change.
- **Catalog.** `agent_tool_catalog_sources` and `agent_tool_catalog_entries`
  record registered Core/adapter/MCP sources, validated schemas, class,
  read-only/side-effect flags, roles, handler kind (`tool_kind`), scope
  requirement (`scope_requirement`) and default scope. Registration creates an
  untrusted source; one audited Owner action trusts it. A tool from an
  unregistered or untrusted source never auto-grants, and the effective policy's
  `trusted_sources` is a second gate. Custom bounded tool ids are accepted when
  the catalog declares a supported kind with the canonical validation contract;
  unknown or disabled tools fail closed ([tool capabilities](tool-capabilities.md)).
- **Grants.** Core alone issues `agent_tool_grants`, bound to Campaign,
  operation, role, session, attempt, WorkUnit, tool, source, class, scope and
  policy revision. They have a TTL, `ACTIVE/CONSUMED/EXPIRED/REVOKED` states,
  immutable identity fields, a digest and append-only audit. A model cannot
  issue, widen, extend or transfer one.
- **Scope.** `WRITE_SCOPED` uses the exact frozen WorkGraph unit paths, bounded
  by the project boundary; `../secret`, absolute paths and `.git` are rejected.
  `EXECUTE_FROZEN` carries exact argv. `EXECUTE_ARBITRARY` is lease-bound,
  without network or secrets, but remains Owner-gated until a Worker `exec`
  transport exists. `NETWORK` and `SECRETS` require an approved Owner request;
  a `NETWORK` grant only accepts an explicit permitted `url` argument and fails
  closed for any other argument shape. `EXTERNAL_SIDE_EFFECT` authorizes the tool call only and never
  replaces delivery/PR/merge authorization.
- **Missing tool.** Core searches the trusted catalog by exact id or capability,
  auto-grants when the class/source/role/scope permit, otherwise creates a
  non-blocking Owner request. A missing tool records `REPLAN_REQUIRED`. When a
  replan consumer is configured, Core admits and dispatches a Planner `plan`
  handoff to the Campaign's active Planner session and stores the real handoff
  id; a per-request dispatch token lease (CAS) ensures concurrent resolutions
  create exactly one handoff, and a repeated resolution reuses the open one.
  The production Core path claims/runs the handoff with `run_planner` and the
  configured provider, records the Planner verdict, completes the handoff and
  marks the request `RESOLVED`; when `max_replans_before_escalation` is non-null
  (`null` = unlimited after W6), after that many replans the request
  becomes `ESCALATED`. Without a stored provider credential, active Planner session or
  executable Planner route, Core escalates immediately with
  `REPLAN_RUNNER_UNAVAILABLE`; a runner/model failure escalates with
  `REPLAN_RUNNER_FAILED`. Completion and request resolution are atomic, a
  COMPLETED handoff is reused instead of dispatching a second paid Planner call,
  `ESCALATED` is terminal, and startup reconciliation repairs crash windows
  (including completing a RUNNING handoff with a paid VALID verdict). A model
  only proposes the need and reason; Core owns the dispatch, fence, run and
  escalation.
- **Owner authority.** Policy writes, catalog source/entry registration and
  trust, grant revocation and Owner request decisions require an authenticated
  browser device session plus CSRF; a bearer-only operator credential is
  rejected with `OWNER_DEVICE_SESSION_REQUIRED`. `NETWORK`, `SECRETS` and
  `EXECUTE_ARBITRARY` are permanently Owner-granted and cannot be moved to
  `auto_grant_classes` by a policy revision.
- **Compilation and validation.** One Core function intersects pack, trusted
  catalog, ACTIVE grants and scope; the model and Worker receive only that set.
  The Worker revalidates the exact local grant (attempt, WorkUnit, TTL,
  path/argv) and sends the `grant_id` for gateway calls; Core revalidates it
  against the live lease, attempt, tool and scope. A forged, expired, revoked or
  cross-attempt grant is rejected. `gateway_call` appears only when a granted
  gateway tool survives; the full role catalog is never substituted.

There is no global tool list, no model-selected tool and no permanent grant.
Owner UI for acquire/trust/approve/revoke is a separate delivery; until then,
the Core APIs are the only surface.

## 7. Per-role model routes

### 7.0 Role definition versus Owner configuration

Two records are deliberately separate:

| Record | Owner | Contents | Mutability |
|---|---|---|---|
| Role definition | Core code/release | `role_id`, mechanism, authority, tool pack id/revision, specialization vocabulary, output schema, definition revision | Code-owned; immutable per definition revision; not writable through the configuration API |
| Role route/configuration | Owner (or delegated operator) | provider, model, thinking, verified-capability binding, limits, fallback, enabled, default, runtime/supervisor policy revisions | Revisioned configuration; cannot change authority, tool pack or output schema |

The configuration API may select a route, policy, enabled/default state and
fallback. It may **not** add a tool, widen authority, change the output schema or
change the role-definition revision. Such a request fails with
`ROLE_DEFINITION_IMMUTABLE`. The exact role-definition revision is frozen into
the campaign/plan and shown read-only in Office.

Tool acquisition is a **third, separate record**. The effective
`agent_tool_grant_policy_revisions` revision selects auto/owner class
dispositions, trusted sources, TTL/replan bounds and `source_manifest`; it
cannot change a role definition, a route, a frozen pack, an ActionSpec scope or
an issued grant. A policy write never mints a grant. Grants are issued later per
attempt, as described in §6.1, and a pending Owner request fails closed if the
policy revision changed.

### 7.1 Route record

A `role_route` revision contains:

| Field | Type | Required | Rule |
|---|---|---|---|
| `route_id` | ID | yes | immutable identity |
| `role_id` | role enum | yes | canonical role |
| `role_definition_revision` | integer | yes | exact code-owned authority/tool-pack/output-schema revision |
| `display_name` | string | yes | operator label |
| `provider` | string | yes | configured provider connection |
| `model` | string | yes | advertised by the connection or an explicit tested route |
| `base_url` | string/null | no | explicit provider override; never a secret |
| `thinking` | enum | yes | `OFF`, `LOW`, `MEDIUM`, `HIGH`, `PROVIDER_DEFAULT` |
| `thinking_budget_tokens` | integer/null | no | provider-supported; explicit when used |
| `capabilities` | object | yes | `declared` and `verified` route capabilities with verification metadata |
| `limits` | object | yes | provider-derived output bound and technical request bounds; no model-request deadline |
| `fallback_route_id` | ID/null | no | explicit fallback route; default `null`; only on the role/route |
| `fallback_on` | array | yes | availability/timeout/rate-limit classes; default `[]` |
| `max_fallback_attempts` | integer | yes | default `0`; capability/schema/authority errors never fallback |
| `enabled` | boolean | yes | disabled routes never dispatch |
| `is_default` | boolean | yes | exactly one enabled default per enabled role; a disabled role may have none |
| `revision` | integer | yes | monotonic; old revisions immutable; unique per `role_id` |
| `source_manifest` | object | yes | field-path → `EXPLICIT`/`SEEDED_DEFAULT`/`POLICY_DEFAULT`/`ROLE_DEFAULT`/`PROVIDER_DEFAULT`/`DEPLOYMENT_CEILING` |
| `created_by` | principal | yes | authenticated Owner or explicitly delegated operator |
| `created_at` | timestamp | yes | Core clock |
| `reason` | string | yes | audit rationale |
| `supersedes_revision` | integer/null | no | previous revision |

`role_id` and `revision` form a unique key. The route record cannot contain
`authority`, `tool_pack_id`, `tool_pack_revision` or `output_schema`; those
belong to the code-owned role definition.

### 7.2 Capability record

```text
capabilities:
  declared:
    structured_output: boolean
    tool_calls: boolean
    streaming: boolean
    context_window_tokens: integer
    max_output_tokens: integer
    reasoning: boolean
    vision: boolean
    provider_mode: string
    transport: string
  verified:
    structured_output: boolean
    tool_calls: boolean
    streaming: boolean
    context_window_tokens: integer
    max_output_tokens: integer
    reasoning: boolean
    vision: boolean
    provider_mode: string
    transport: string
  verified_at: timestamp
  verification_source: PROVIDER_PROBE | ADAPTER_TEST | REGISTRY_ATTESTATION
  evidence_ref: string
```

The verification metadata applies to the verified capability set. The route is
executable for a role only when every required capability is `true` in the
**verified** set and `verified_at`, `verification_source` and `evidence_ref` are
non-empty. A provider-declared capability that
Core has not verified is insufficient for a required capability and fails with
`ROLE_CAPABILITY_UNVERIFIED`. The verified `max_output_tokens` and
`context_window_tokens` are the source of the effective bounds; there is no
fixed product output cap.

### 7.3 Limits record

```text
max_input_tokens: integer
max_output_tokens: integer      # derived from verified provider capability
max_in_flight: integer
max_handoff_bytes: integer
```

These are technical request/operation bounds. `max_output_tokens` is derived
from the provider's verified capability and the role output schema; it is not a
fixed product constant. There is no model-request deadline in the route. They
are not cumulative token, turn, attempt, session, repair or cost allowances.
Monetary authority remains in the shared inference envelope and ledger
(ADR-0034). A route or provider may narrow a deployment ceiling; it may never
widen it. Liveness/transport guards live in `agent_runtime_policy` and may only
act on a call that has stopped progressing.

### 7.4 Validation and fail-closed behavior

Before dispatch, Core validates:

1. the role exists, is model-backed, and its code-owned definition revision
   matches the frozen plan;
2. a route revision is selected explicitly (default or direct reference);
3. the route is enabled and its provider connection exists, is enabled and has
   a decryptable credential;
4. the adapter supports the role transport;
5. the model is advertised by the connection, or is an exact tested registry
   route;
6. every required capability is `true` in the verified set with
   `verified_at`, `verification_source` and `evidence_ref`;
7. the effective input/output bounds fit the verified provider capability, the
   deployment ceilings and the role's context requirement;
8. the thinking level is supported;
9. the fallback, if any, is enabled, acyclic, verified-capable and visible; it
   exists only on the role/route;
10. the route revision is current for the frozen plan/campaign.

A failure returns a typed blocker and performs no model call. Stable error codes:

| Code | Meaning |
|---|---|
| `ROLE_ROUTE_MISSING` | no default/direct route for the role |
| `ROLE_ROUTE_DISABLED` | selected route is disabled |
| `ROLE_ROUTE_STALE` | route revision is not the frozen/current revision |
| `ROLE_PROVIDER_UNAVAILABLE` | provider connection missing, disabled or unreadable |
| `ROLE_MODEL_UNAVAILABLE` | model is not advertised/tested |
| `ROLE_CAPABILITY_UNSUPPORTED` | required structured output/tools/context/transport missing from the declared set |
| `ROLE_CAPABILITY_UNVERIFIED` | capability is declared true but lacks verified evidence or is false in the verified set |
| `ROLE_CONTEXT_TOO_SMALL` | effective context cannot hold the role's minimum |
| `ROLE_OUTPUT_SCHEMA_UNSUPPORTED` | provider cannot enforce the required schema |
| `ROLE_TOOL_PACK_UNSUPPORTED` | selected adapter cannot expose the required tool pack |
| `ROLE_FALLBACK_DISABLED` | fallback requested but disabled |
| `ROLE_FALLBACK_INVALID` | fallback is cyclic, disabled, incapable, unverified or stale |
| `ROLE_ROUTE_REVISION_CONFLICT` | concurrent revision change |
| `ROLE_DEFINITION_IMMUTABLE` | configuration attempted to change authority/tool pack/output schema/definition revision |

### 7.5 Effective route ledger

Every model call records the **effective** route and the route it attempted:

- role, role-definition revision, specialization, identity, principal, session;
- campaign, operation, WorkUnit, handoff;
- `route_id` and `route_revision`;
- provider, model, base URL hash (never the raw secret-bearing URL), thinking;
- adapter/transport and declared/verified capability snapshot hash with
  `verified_at`, `verification_source` and `evidence_ref`;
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
- Every effective value is displayed in Office with its source. The taxonomy is:
  - `EXPLICIT`: the Owner selected the exact value.
  - `SEEDED_DEFAULT`: the exact initial value persisted when the first policy
    revision is created.
  - `POLICY_DEFAULT`: a value inherited from an explicitly referenced policy
    revision (for example a role route using the runtime policy's default).
  - `ROLE_DEFAULT`: a value declared by the code-owned role definition.
  - `PROVIDER_DEFAULT`: a provider/model-declared default.
  - `DEPLOYMENT_CEILING`: an outer deployment safety bound.

  Each revision stores a `source_manifest` mapping every field path to its
  source; a missing entry is a validation error. Defaults in
  `agent_runtime_policy` and `supervisor_policy` are persisted as
  `SEEDED_DEFAULT`; a value inherited from another policy revision is
  `POLICY_DEFAULT`.
- A read-only deployment ceiling is shown with its exact name/revision. It is
  not hidden in a log or a source file.
- When sources conflict, the **strictest value wins**: the smallest numeric
  bound, the intersection of verified capabilities, and the most restrictive
  boolean. The source recorded is the source of that winning value. An explicit
  value can never widen a deployment ceiling.
- A default is persisted as an explicit revision value, not applied by code when
  a field is missing. A missing required field fails validation.
- A route or policy revision that would change behavior must be persisted and
  approved before the campaign that uses it starts.
- An active campaign keeps the route/policy revisions it froze. A later revision
  affects only new work unless an explicit, audited migration says otherwise.

### 7.8 Initial role policy proposal

This table is **qualitative only** and is not a default. It does not select a
route or an executable bound. Before dispatch, the Owner must approve an exact
`role_route` revision with concrete provider/model, thinking budget, context
budget and technical limits; no dispatch may use this table as a default. The
required capabilities and fail-closed rules remain binding.

| Role | Required capabilities | Thinking intent | Context intent | Rationale |
|---|---|---|---|---|
| `lead` | structured output | `LOW` | `SMALL` | Routing only; no specialist context |
| `triage` | structured output, tool calls | `MEDIUM` | `MEDIUM` | Intent, route, stack and ambiguity |
| `planner` | structured output, tool calls, long context | `HIGH` | `LARGE` | WorkGraph decomposition and path constraints |
| `spec_manager` | structured output, long context | `HIGH` | `LARGE` | Observable requirements and negative cases |
| `explorer` | structured output, tool calls | `MEDIUM` | `MEDIUM` | Bounded read-only evidence |
| `librarian` | structured output, tool calls, long context | `MEDIUM` | `LARGE` | Ranked, sourced knowledge |
| `implementer` | structured output, tool calls, long context | `MEDIUM` | `LARGE` | Coding and command execution inside a lease |
| `repairer` | structured output, tool calls, long context | `HIGH` | `LARGE` | Exact-candidate diagnosis and bounded repair |
| `reviewer` | structured output, long context | `HIGH` | `LARGE` | Independent candidate review |
| `supervisor` | structured output | `MEDIUM` | `MEDIUM` | Bounded telemetry/handoff diagnosis |

A provider/model is not eligible for a role merely because it is cheaper or
faster. The capability check precedes any cost/latency preference. If the
Owner wants a cheaper Lead or a more expensive reviewer, that is an exact,
visible route revision with a persisted source; it is not a prompt-only change
or a qualitative-table default.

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
| `parent_handoff_id` | ID/null | no | earlier handoff in the same campaign; a cycle is `HANDOFF_PARENT_CYCLE`; depth within policy |
| `correlation_id` | ID | yes | stable across retries and receipts |
| `idempotency_key` | string | yes | unique for `(campaign_id, from_role, to_role, task, idempotency_key)`; replay returns the prior receipt |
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
| `lease_generation` | integer/null | conditional | exact fencing generation paired with `lease_id`; required with a lease and excluded from no-lease roles |
| `budget` | object | yes | `{ "telemetry_only": true }`; no authority or cap |
| `context_manifest` | object | yes | artifact refs, compaction count and summary hash |
| `created_at` | timestamp | yes | Core clock |
| `expires_at` | timestamp | yes | `created_at + agent_runtime_policy.handoff_ttl_secs`; not in the past |
| `revision` | integer | yes | 1 for a new handoff; later revisions only by Core |

Core adds an output-only `core_receipt` (validation/dispatch/completion hash,
Core identity and `replayed: boolean`). An agent-supplied `core_receipt` is
rejected.

### 8.2 `constraints` fields

| Field | Type | Required | Rule |
|---|---|---|---|
| `allowed_paths` | array | yes | canonical relative paths; subset of the frozen spec/lease; may be empty for a non-writing role |
| `forbidden_paths` | array | no | protected paths; merged with Core policy |
| `risk` | `R0`–`R3` | yes | read-only echo of the exact Core-frozen value; a mismatch is rejected |
| `assurance` | enum | yes | `NONE`, `STANDARD`, `ELEVATED`, `CRITICAL`; read-only echo of the exact Core-frozen value; a mismatch is rejected |
| `tool_pack_revision` | string | yes | exact compiled pack revision derived from §6 |
| `read_only` | boolean | yes | must agree with the role |
| `work_unit_id` | ID/null | conditional | required for implementer/repairer |
| `candidate_sha` | string/null | conditional | required for repair/review of a candidate |
| `repair_packet_id` | ID/null | conditional | required for repair |
| `spec_revision` | integer/null | conditional | exact frozen revision |
| `work_graph_revision` | integer/null | conditional | exact frozen revision |
| `reviewer_role` | enum/null | conditional | required for reviewer; one of `FUNCTIONAL`, `ARCHITECTURE`, `CODE_QUALITY`, `SECURITY`, `TESTING`, `OPERABILITY` |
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
| `explore` | `lead`/Core | `explorer` | `factory.evidence_pack.v1` |
| `research` | `lead`/Core | `librarian` | `factory.knowledge_pack.v1` |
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
output. The Planner returns its WorkGraph to Core and does not emit `explore` or
`research`; only Lead/Core emit those tasks. A deterministic role→edge→pack test
enforces this table against §6.

### 8.4 Validation

Core validates in this order and stops at the first failure:

1. envelope size, schema literal, required fields and unknown fields;
2. IDs, timestamps and revision syntax (not expiry yet);
3. role/task syntax needed to form the key (not edge authorization yet);
4. **idempotency lookup** by
   `(campaign_id, from_role, to_role, task, idempotency_key)`:
   - if a prior handoff exists, compute the canonical request digest. A matching
     digest returns the prior durable receipt for its current state
     (validation/dispatch/accepted/running/completion/failure/rejection/cancel/
     expiry) with `core_receipt.replayed=true`, even if the prior handoff
     expired, its lease was released or the campaign is now terminal. A
     different digest returns `HANDOFF_DUPLICATE`.
   - only a new key continues to the remaining checks;
5. canonical roles, edge, expected schema and retired-edge authorization for a
   new handoff;
6. parent handoff existence, same campaign, no cycle (`HANDOFF_PARENT_CYCLE`)
   and depth within policy;
7. campaign/operation state and terminal cancellation;
8. expiry;
9. `from_session_id` ownership by `from_role`/`from_principal_id` and active
   state;
10. `to_session_id` compatibility, if supplied;
11. lease validity, exact `lease_generation`, fencing and one-writer rule;
12. `constraints` against the frozen spec, allowed paths, tool pack, risk,
    assurance and role authority; `risk` and `assurance` must equal the
    Core-frozen values;
13. `inputs` and `evidence_refs` size, schema and secret/authority rejection;
14. `context_manifest` references, hashes and compaction count;
15. capability/route validation for the target role;
16. persistence of the validation receipt and dispatch.

A replay is available when the prior handoff's `from_role`, `to_role` and `task`
values are still recognized as key fields, even if the edge itself was retired.
If a role or task enum value was removed, Core cannot form the idempotency key
and returns `HANDOFF_ROLE_UNKNOWN` or `HANDOFF_SCHEMA_UNSUPPORTED` without a
replay; that limitation is explicit, not a silent second effect.

The canonical request digest is SHA-256 over a canonical JSON encoding (RFC 8785
JCS or Core's equivalent canonical encoder) of the immutable request fields:
`schema`, `campaign_id`, `operation_id`, `parent_handoff_id`, `correlation_id`,
`idempotency_key`, `from_role`, `from_session_id`, `from_principal_id`,
`to_role`, `to_session_id`, `task`, `expected_schema`, `inputs`, `constraints`,
`evidence_refs`, `lease_id`, `lease_generation`, `budget` and
`context_manifest`. It excludes `handoff_id`, `created_at`, `expires_at`,
`revision` and `core_receipt`. The unique index uses
the same five-field key as the lookup, not `(campaign_id, idempotency_key)`.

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

Receipt states are complete and durable: `VALIDATED`, `DISPATCHED`,
`ACCEPTED`, `RUNNING`, `COMPLETED`, `FAILED`, `REJECTED`, `CANCELLED`,
`EXPIRED` and the replay marker `REPLAYED` (returned with the prior receipt, not
a new handoff state). Every transition above has a receipt; a missing receipt is
a persistence failure, not an implicit state.

Only Core performs transitions. A target cannot mark itself `COMPLETED`,
`ACCEPTED` or `CANCELLED`. A retry creates a new handoff/attempt with a new
idempotency key and reservation; it never rewrites the failed handoff. A replay
is not a new state: it returns the prior receipt with `core_receipt.replayed=true`
and performs no new model call or effect.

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
| `HANDOFF_DUPLICATE` | idempotency key already used with a different canonical request digest |
| `HANDOFF_CANCELLED` | campaign/handoff cancelled |
| `HANDOFF_OUTPUT_INVALID` | output failed strict decode or domain validation |
| `HANDOFF_OUTPUT_TRUNCATED` | measured length stop with no usable output |
| `HANDOFF_PARENT_CYCLE` | parent chain contains a cycle |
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
    "tool_pack_revision": "planner-2026-11-25.1",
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
| `reviewer` | `factory.review_receipt.v1` | exact candidate/plan/spec; one of the six reviewer roles; principal matches the frozen assignment; findings canonical; no approval of own work |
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
| `RETRY` | Retry a typed retryable failure/attempt | Core validates retryability, lease, budget and policy; creates a new attempt/handoff with a new reservation inside the same frozen monetary authorization |
| `REPLAN` | The current plan direction is wrong | Core creates a planning handoff to `planner`; the Planner returns `factory.work_graph.v1`; Core validates and freezes it. Core never authors a WorkGraph and never accepts a replan without a Planner receipt; frozen spec is not silently changed; owner confirmation by default |
| `ESCALATE` | Owner decision is required | Core opens a bounded owner decision; no state mutation beyond a hold |
| `PAUSE` | Stop new work while preserving state | Core applies the configured pause mode; state/candidate preserved; resume is explicit |
| `ABORT` | Terminate the operation/campaign | Owner confirmation; Core cancels and fences; no acceptance claim |

`ACCEPT`, `MERGE`, `DEPLOY`, `GRANT`, `WIDEN_SCOPE` and similar decisions are not
in the enum and are rejected as `SUPERVISOR_DECISION_FORBIDDEN`.

### 10.4 `supervisor_policy` fields

All fields are persisted in a revision. A field with a default below is persisted
as `SEEDED_DEFAULT` (or `POLICY_DEFAULT` when inherited from an explicit policy
revision); for example `enabled=false` is a `SEEDED_DEFAULT`. A required field
without a default fails when absent. Office displays the effective value and its
source; the revision records the author. A `PROJECT`
scope requires `project_ids`; an `OPERATION` scope requires `campaign_ids`; a
`CAMPAIGN` scope may use an empty `campaign_ids` only when the policy applies to
every campaign in the deployment.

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
| `max_context_bytes` | integer | `65536` | bounded input; not an output cap |
| `liveness_probe_interval_secs` | integer | `30` | probe a non-progressing supervisor call; reset on progress |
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
| `no_progress.observation_probe_secs` | integer | `900` | probe/reconcile a non-progressing operation; not a call deadline |
| `no_progress.hard_stop` | enum | `ESCALATE_OWNER` | fixed; supervisor cannot reset |
| `no_progress.verified_evidence_only` | boolean | fixed `true` | only verified progress resets |
| `no_progress.max_consecutive_escalations` | integer | `2` | then Owner-required |
| `source_manifest` | object | required | field path → explicit source |
| `created_by` | principal | required | authenticated Owner or explicitly delegated operator |
| `created_at` | timestamp | required | Core clock |
| `reason` | string | required | audit rationale |
| `supersedes_revision` | integer/null | `null` | previous revision |

The supervisor output bound is derived from the selected route's verified
`max_output_tokens` and the finding/proposal schema; there is no fixed 4096
product cap. `liveness_probe_interval_secs` probes a non-progressing supervisor
call and resets on progress; it is not a call deadline. A non-streaming
supervisor call follows `liveness.non_streaming_model_guard` (`TRANSPORT_ALIVE`
or `EXPLICIT_CANCEL`), never elapsed time. The supervisor route's
fallback is configured on the exact route (§7.6), not duplicated in this policy.
It is disabled by default and must be visible with the route revision.

### 10.5 Apply rules

- `PROPOSAL_ONLY`: Core records the finding/proposal and opens an authenticated
  **Owner** decision surface. Only the Owner can decide; the Lead may surface
  the pending decision but cannot apply it. No transition occurs until the Owner
  decides. `ESCALATE` and `ABORT` always require Owner confirmation.
- `CORE_APPLIES_SAFE`: Core may apply only decisions listed in
  `auto_apply_decisions`, and only when the proposal passes evidence, policy,
  lease, budget and risk validation. `ESCALATE` and `ABORT` remain
  owner-confirmed. `REPLAN` and `PAUSE` are owner-confirmed by default.
  `CORE_APPLIES_SAFE` may *start* a replanning handoff to the Planner, but it
  cannot accept a plan without the Planner's validated receipt.
- A proposal cannot apply twice. The idempotency key and `SupervisionDecision`
  make application idempotent.
- Under `PROPOSAL_ONLY`, a decision from the `lead` principal or any non-Owner
  actor is rejected with `SUPERVISOR_OWNER_REQUIRED`; the Lead is a routing role,
  not the supervisor's decision authority.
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
route narrows a technical bound. It does not create productivity caps. Every
field is persisted. A field with a default below is persisted as
`SEEDED_DEFAULT` (or `POLICY_DEFAULT` when inherited from an explicit policy
revision); for example `max_concurrent_agents_total=8` is a `SEEDED_DEFAULT`.
A field whose default is `DEPLOYMENT_CEILING` takes the deployment value and
records that source. A required field without a default fails when absent. The
`source_manifest` records the exact source of each value.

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
| `handoff_ttl_secs` | integer | `900` | handoff `expires_at` derivation; not a model-call deadline |
| `max_context_bytes` | integer | `1048576` | context assembly bound |
| `context.compact_at_percent` | integer | `70` | effective-context trigger |
| `context.max_consecutive_compactions` | integer | `2` | then audited handoff |
| `context.handoff_at_stable_milestone` | boolean | `true` | stable boundary |
| `context.require_probe_after_handoff` | boolean | `true` | new session verifies |
| `liveness.probe_interval_secs` | integer | `30` | probe an operation that has not reported progress; does not fail a progressing call |
| `liveness.reset_on_progress` | boolean | fixed `true` | any configured progress signal resets the guard |
| `liveness.progress_signals` | array | `["PROVIDER_STREAM_CHUNK", "TOOL_OUTPUT", "WORKER_HEARTBEAT", "CORE_SESSION_HEARTBEAT", "DURABLE_EVENT"]` | signals that prove the operation is progressing |
| `liveness.heartbeat_sources` | array | `["PROVIDER_STREAM", "WORKER_PROCESS", "CORE_SESSION"]` | who emits a heartbeat: provider stream chunk/keepalive, Worker process/container liveness, Core session/lease liveness |
| `liveness.heartbeat_interval_secs` | integer | `15` | Worker/Core heartbeat cadence; not an output deadline |
| `liveness.streaming_model_guard_secs` | integer | `300` | applies **only** when `capabilities.verified.streaming=true`; cancel/reconcile after no provider stream event for this interval |
| `liveness.non_streaming_model_guard` | enum | `TRANSPORT_ALIVE` | for non-streaming calls use `TRANSPORT_ALIVE` or `EXPLICIT_CANCEL`; never elapsed-time failure while the transport is alive |
| `liveness.tool_process_guard` | enum | `PROCESS_ALIVE` | long tools/builds with no output use `PROCESS_ALIVE` or `EXPLICIT_CANCEL`; Worker process heartbeat, not an output deadline |
| `session_idle_timeout_secs` | integer | `300` | close an idle session, not an active progressing call |
| `lease_ttl_secs` | integer | `900` | fencing/lease bound |
| `lease_renewal_grace_secs` | integer | `60` | renew before TTL; expired lease cannot write |
| `lease_renewal_interval_secs` | integer | `120` | renewal cadence while the holder is live |
| `heartbeat_interval_secs` | integer | `15` | liveness |
| `cancel_grace_secs` | integer | `10` | graceful cancellation |
| `retry_decision` | enum | `CORE_OR_OWNER` | explicit Core/Owner/supervisor `RETRY`; no automatic retry loop |
| `pause_mode` | enum | `PAUSE_NEW_DISPATCH` | same semantics as §10.6 |
| `cooldown_secs` | integer | `300` | dispatch cooldown after a pause |
| `no_progress.diagnose_after_stagnant_checkpoints` | integer | `2` | deterministic |
| `no_progress.escalate_after_unsuccessful_replans` | integer | `1` | deterministic hard stop |
| `no_progress.observation_probe_secs` | integer | `900` | probe/reconcile a non-progressing operation; not a call deadline |
| `no_progress.hard_stop` | enum | `ESCALATE_OWNER` | fixed |
| `no_progress.verified_evidence_only` | boolean | fixed `true` | only verified progress resets |
| `resource_governor.high_watermark_percent` | integer | `80` | backpressure |
| `resource_governor.low_watermark_percent` | integer | `60` | backpressure release |
| `resource_governor.max_worktrees` | integer | `8` | resource bound |
| `resource_governor.max_disk_bytes` | integer | `DEPLOYMENT_CEILING` | resource bound; value comes from the deployment ceiling |
| `resource_governor.max_memory_bytes` | integer | `DEPLOYMENT_CEILING` | resource bound; value comes from the deployment ceiling |
| `observability.record_effective_route` | boolean | fixed `true` | per call |
| `observability.record_handoffs` | boolean | fixed `true` | per handoff |
| `observability.record_tool_events` | boolean | fixed `true` | bounded/redacted |
| `observability.redact_raw_prompts` | boolean | fixed `true` | no raw prompt/reasoning |
| `observability.usage_granularity` | enum | `PER_CALL` | per-call ledger |
| `source_manifest` | object | required | field path → explicit source |
| `created_by` | principal | required | authenticated Owner or delegated operator |
| `created_at` | timestamp | required | Core clock |
| `reason` | string | required | audit rationale |
| `supersedes_revision` | integer/null | `null` | previous revision |

Fallback is a per-role route property (§7.6), not a global runtime default. The
runtime policy cannot create a fallback or widen one.

### 11.1 Retry semantics

- There is no fixed schema-repair, truncation-retry or transport-retry product
  count. Each attempt has a new request digest and reservation inside the same
  frozen monetary authorization/envelope; a retry cannot create or widen an
  envelope. A failed attempt is never reused.
- A transport failure is recorded. A retry is an explicit Core/Owner/supervisor
  `RETRY` decision with a new attempt; there is no automatic retry loop.
- A repeated identical failure does not earn progress. It advances the
  deterministic no-progress counters, which are the only automatic productivity
  stop.
- A liveness/transport guard may cancel/reconcile an attempt that has stopped
  progressing. It must reset on any progress event and must never fail a call
  that is still progressing.
- A retry cannot widen scope, change the frozen spec, reuse a candidate or grant
  budget.

**Why the remaining guards are not productivity caps.** `liveness.probe_interval_secs`,
`liveness.reset_on_progress`, `liveness.progress_signals`,
`liveness.heartbeat_sources`, `liveness.heartbeat_interval_secs`,
`liveness.streaming_model_guard_secs`, `liveness.non_streaming_model_guard`,
`liveness.tool_process_guard`, `session_idle_timeout_secs`, `lease_ttl_secs` and
`cancel_grace_secs` are operational safety/liveness bounds.

- `PROVIDER_STREAM` emits `PROVIDER_STREAM_CHUNK`/keepalive; `WORKER_PROCESS`
  emits `WORKER_HEARTBEAT` while its process/container is alive even with no
  output; `CORE_SESSION` emits `CORE_SESSION_HEARTBEAT` from the Core
  session/lease.
- `streaming_model_guard_secs` applies only when the verified capability says
  `streaming=true`; it resets on every provider stream event.
- A non-streaming model call uses `TRANSPORT_ALIVE` or `EXPLICIT_CANCEL`. It is
  never failed by elapsed time while its transport is alive; transport loss is
  reconciled/cancelled.
- A long tool/build with no output uses `PROCESS_ALIVE` or `EXPLICIT_CANCEL`. It
  is never failed by an output deadline while the Worker reports the process
  alive; process death is reconciled/cancelled.
- `session_idle_timeout_secs` closes an idle session, not an active call;
  `lease_ttl_secs`/`cancel_grace_secs` are fencing/cancellation safety bounds.

The guards detect a dead/hung operation and reconcile or cancel it; they do not
impose a total model-call deadline or a per-campaign productivity quota. The
deterministic no-progress breaker remains the only automatic productivity
stop; a liveness guard may only terminate an operation that has stopped
progressing.

The concurrency, queue, handoff/context byte and worktree bounds are
resource/safety bounds. They may reject or delay new work at capacity, but they
never fail an in-progress call that is still within its resource envelope and
never act as a token/turn/retry productivity quota.

## 12. Persistence

The implementation requires new SQLx migrations after the latest applied
revision (the exact number is assigned at implementation). Proposed tables:

| Table | Purpose | Key constraints |
|---|---|---|
| `agent_roles` | code-owned canonical role definition: authority, tool pack, specialization vocabulary and output schema | unique `(role_id, definition_revision)`; not writable through the Owner configuration API |
| `agent_principals` | provisioned role identities and service principals | unique `(role_id, identity_id)`; immutable principal; never a human operator principal |
| `role_routes` | per-role provider/model/thinking/verified capabilities/limits/fallback and source manifest | unique `(role_id, revision)`; one enabled default per enabled role; immutable revisions; no secret |
| `agent_sessions` | role activation, role-definition revision, principal, route, lease, context manifest, lifecycle | unique session; one role/campaign; fenced generation |
| `leases` | write lease, generation/fencing token, TTL, renewal and release | unique lease; one active writer per path/WorkUnit; expired lease cannot write |
| `handoffs` | `factory.handoff.v1` envelope and state | unique `handoff_id`; unique `(campaign_id, from_role, to_role, task, idempotency_key)`; FK campaign/operation |
| `handoff_receipts` | receipts for `VALIDATED`/`DISPATCHED`/`ACCEPTED`/`RUNNING`/`COMPLETED`/`FAILED`/`REJECTED`/`CANCELLED`/`EXPIRED` plus replay | append-only; unique receipt per transition; `replayed` flag |
| `role_verdicts` | decoded/domain-validated role outputs | unique session/handoff/schema; output hash |
| `supervision_findings` | supervisor findings | FK session/campaign; bounded evidence |
| `intervention_proposals` | typed `CONTINUE`–`ABORT` proposals | FK finding; decision enum; TTL |
| `supervision_decisions` | Core disposition and applied transition | append-only; policy revision |
| `role_usage` | per-role/call tokens, latency, cost, outcome | telemetry only; no authority |
| `agent_runtime_policy_revisions` | runtime policy revisions | content hash; immutable |
| `supervisor_policy_revisions` | supervisor policy revisions | content hash; immutable |
| `agent_role_audit` | route/policy/session/handoff audit events | append-only |

Indexes at minimum: `agent_roles(role_id, definition_revision)` unique,
`agent_principals(role_id, identity_id)` unique,
`role_routes(role_id, revision)` unique, `role_routes(role_id, is_default,
enabled)`, `agent_sessions(campaign_id, role_id, state)`,
`leases(work_unit_id, state)`, `leases(expires_at)`, `handoffs(campaign_id,
state)`, `handoffs(campaign_id, from_role, to_role, task, idempotency_key)`
unique, `supervision_findings(campaign_id, created_at)`,
`intervention_proposals(finding_id, state)` and `role_usage(session_id,
created_at)`.

Rules:

- Migrations are versioned, transactional and tested forward. A destructive
  change requires a separate migration decision; no silent data loss.
- `.sqlx` offline metadata is updated in the same delivery.
- Role definitions are code-owned and immutable per definition revision; the
  `agent_roles` definition revision and the `role_routes` revision are each
  unique per `role_id` (the review shorthand `(role_id, revision)`). The Owner
  configuration API cannot mutate authority, tool pack or output schema; only
  route/policy/enabled/default selection is writable.
- Role principals are provisioned and persisted in `agent_principals`; they are
  service principals, never the human Owner/operator principal.
- Route/policy revisions are immutable. A change creates a new row with
  `supersedes_revision` and an audit event; `(role_id, revision)` is unique.
- Leases carry a TTL, renewal interval and fencing generation. Renewal is
  allowed only for a live holder with progress; an expired/released lease cannot
  write, and a stale generation is rejected even after a race or restart.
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

These are the target stable endpoints. The S2b internal Core API implements the
equivalent prepare/read/replay/cancel/supervision operations under
`/campaigns/{id}/agent-runtime`, `/campaigns/{id}/agent-handoffs` and
`/campaigns/{id}/agent-supervision`; no Office surface consumes them yet. Exact
paths may still change; the contract requires the capability, authorization and
projection semantics.

| Method | Path | Purpose |
|---|---|---|
| `GET` | `/settings/agents/roles` | list code-owned role definitions and effective Owner configuration |
| `PUT` | `/settings/agents/roles/{role}` | create an Owner route/policy/enabled/default revision; cannot change authority, tool pack, output schema or role-definition revision |
| `POST` | `/settings/agents/roles/{role}/validate` | validate provider/model and declared/verified capabilities without dispatch |
| `GET` | `/settings/agents/runtime` | read the effective runtime policy |
| `PUT` | `/settings/agents/runtime` | create a runtime policy revision |
| `GET` | `/settings/agents/supervisor` | read the effective supervisor policy |
| `PUT` | `/settings/agents/supervisor` | create a supervisor policy revision |
| `GET` | `/campaigns/{id}/handoffs` | read the handoff ledger |
| `GET` | `/campaigns/{id}/supervision` | read findings, proposals and decisions |
| `POST` | `/campaigns/{id}/supervision/{proposalId}/decision` | authenticated Owner decision; Lead/role principals are rejected |
| `GET` | `/agents/{participantId}` | role/session identity and context manifest |
| `GET` | `/agents/{participantId}/usage` | per-role telemetry |

All mutations require an authenticated owner session, CSRF/origin checks,
exact revision guards and audit. A role cannot call these endpoints as an
authority.

### 13.2 Office surfaces

- **Execution Profiles / Agents**: a matrix with one row per canonical role and
  columns for the read-only code-owned authority/tool pack/output schema, the
  Owner route, provider/model, thinking, declared/verified capabilities,
  provider-derived output bound, liveness guards, enabled/default, revision,
  validation state and source. A "use default" choice names the exact default
  revision. Authority/tool pack/output schema are read-only.
- **Runtime policy**: concurrency, backpressure, context/compaction, liveness
  (streaming-only stream guard; non-streaming transport/process liveness;
  Provider/Worker/Core heartbeat sources; never a total model-call deadline),
  retry decision (no automatic retry loop), fallback on the role/route, lease
  TTL/renewal, handoff TTL, cancellation and no-progress.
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
| Role | role id, display name, read-only mechanism, authority, tool pack and revision, output schema, definition revision, enabled/default config, revision |
| Route | provider, model, base URL (redacted/hash where secret-bearing), thinking, thinking budget, declared/verified capabilities with `verified_at`/`verification_source`/`evidence_ref`, provider-derived input/output bounds, max in-flight, max handoff bytes, fallback route/conditions/attempts (role/route only), enabled, default, revision, validation state, source manifest |
| Runtime | total/per-project/per-campaign/per-role concurrency, queued operations, model/tool call concurrency, parallel reviewers, writers per path, open handoffs, handoff depth/bytes/TTL, context bytes, compaction threshold/consecutive limit/stable-milestone/probe, liveness probe, streaming-only stream guard, non-streaming transport/process liveness, Provider/Worker/Core heartbeat sources and interval, session/lease TTL/renewal/heartbeat/cancel bounds, retry decision (no automatic retry loop), pause mode/cooldown, no-progress thresholds/hard stop, resource high/low watermarks and worktree/disk/memory bounds, observability flags/granularity, revision, source manifest |
| Supervisor | enabled, route/revision, scope/project ids/campaign ids, every trigger and threshold, trigger window, cooldown, max interventions per campaign/operation/window, intervention window, max concurrent sessions, findings/evidence/context limits, liveness probe, dedupe/proposal TTL, apply mode, auto-apply decisions, owner-confirmation decisions, pause mode/scope/max duration/auto-resume, escalation target, evidence/raw-prompt/secret/telemetry/handoff/finding toggles, redaction profile, no-progress values, revision, source manifest |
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
- No view invents state. The complete Office state set is explicit: loading,
  empty, error, unauthorized, stale-revision, validation-passed,
  validation-failed, unsupported-capability, capability-unverified,
  route-unavailable, role-definition-immutable, replaying, handoff-expired,
  lease-fenced, supervisor-disabled, proposal-pending, owner-required, applied,
  rejected, expired, paused, no-progress-hold, cancelled, recovered,
  internal-only and responsive.
- Every control invokes an authenticated Core operation. A control that cannot
  act is disabled with the Core reason, not decorative.
- Authority, tool pack, output schema and role-definition revision are read-only;
  a request that tries to change them fails with `ROLE_DEFINITION_IMMUTABLE`.
  There is no decorative "edit role" control for code-owned fields.
- In `PROPOSAL_ONLY`, only the Owner decision control is enabled. The Lead can
  surface a pending proposal but has no apply/decide control.
- The UI never presents a fixed model-request deadline, schema/truncation retry
  count or output-token cap. It shows provider-derived output bounds and
  liveness guards with their reset-on-progress semantics.
- Credentials are never returned to the browser. Base URLs are shown in
  redacted/hash form if they contain secrets.

### 13.3 Parity gate

The capability is `CAP-069` in
[the capability registry](../product/capabilities.yaml), marked
`not_implemented`/contract-only. Its Office parity entry is proposed and must
become a `user_facing` entry with real Core APIs, routes, component/browser tests
and candidate-bound evidence before implementation is claimed complete. The
parity checker is a shape/reference gate, not acceptance.

## 14. Lifecycle, recovery and cancellation

### 14.1 Activation

1. Core compiles the `ParticipantPlan` from the frozen route, assurance,
   WorkGraph, risk, candidate impact and policy.
2. Core selects the exact role route/policy revisions and validates them.
3. Core binds the provisioned service identity/principal and creates the
   session. It never substitutes the human Owner/operator principal.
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

### 14.4 Lease TTL, renewal and fencing

- A write lease has an exact holder (role session/principal), WorkUnit/path
  scope, TTL, renewal interval, generation/fencing token and a durable state.
- The holder may renew only while it is live and making progress. Renewal keeps
  the same generation; a new owner receives a higher generation.
- An expired or released lease cannot write. A late/stale holder with an older
  generation is rejected even if its process is still running.
- Core may renew within `lease_renewal_grace_secs`; after TTL plus grace it
  fences the lease and reconciles the attempt. It does not silently transfer a
  live write.
- A recovered session must present the exact lease generation and match the
  durable candidate/base. Otherwise it is `FAILED`/`FENCED`, not reused.
- Lease expiry, renewal and fencing are safety/liveness events, not productivity
  quotas.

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
- there is no fixed model-request deadline, schema/truncation retry count or
  output-token product cap; the no-progress breaker is the only automatic
  productivity stop;
- a liveness guard that cancels a hung call is not progress and does not reset
  the counters; a progressing call is never failed by that guard.

## 17. Observability

Core records, per role and per handoff:

- role/definition revision, specialization, identity, provisioned service
  principal (never the human operator), session and campaign/operation;
- route revision, effective provider/model, thinking, adapter, declared/verified
  capability hash and `verified_at`/`verification_source`/`evidence_ref`;
- handoff ID/parent/correlation/idempotency, state, validation result and
  `replayed` flag;
- output schema, output hash, domain validation and verdict;
- tool pack revision and bounded/redacted tool events;
- lease TTL, renewal, generation/fencing, expiry and release;
- liveness heartbeat source (Provider/Worker/Core), stall/transport outcome and
  explicit cancellation;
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
| **S1** | Contract, role registry, route/runtime/supervisor policy persistence, declared/verified capability validation, effective-route ledger, read-only Office matrix skeleton | Migration/backfill; missing/unverified/incompatible route fails closed; no behavior change to existing campaigns; current three model-backed roles backfilled as explicit revisions |
| **S2** | `triage`, `planner`, `spec_manager` become independent agents; Lead becomes pure coordinator; retire bounded Lead planning/specification calls. **Office:** role/route matrix, validation/blocker states, handoff ledger for these roles, EN/ES and 1440/834/390 browser acceptance | No Lead call site produces triage/WorkGraph/spec; each role has its own session/route/output; old path returns no artifact; old UI controls remain until the replacement surface is accepted; negative inventory |
| **S2.5** | `supervisor` role, findings/proposals/decisions, policy, no-progress integration. **Office:** supervision panel, owner-only decision, proposal states, browser acceptance | Supervisor cannot mutate; `PROPOSAL_ONLY` rejects Lead decisions; limits/cooldown/pause tested; Core applies/rejects; owner confirmation for ESCALATE/ABORT |
| **S3** | `explorer` and `librarian` independent read-only agents with evidence/knowledge packs and allowlists. **Office:** discovery/evidence panels and states, browser acceptance | Read-only proof; source/provenance/freshness; no write path; old discovery surface remains until replacement accepted |
| **S4** | `implementer` and `repairer` per WorkUnit/repair lease; retire Repairer→Implementer route alias. **Office:** role/lease/repair states and browser acceptance | One writer per path; exact candidate/repair packet; old alias absent; crash/cancel tests |
| **S5** | Reviewer fleets by role/identity; retire Reviewer→SemanticReviewer alias. **Office:** six-role fleet matrix, receipts and browser acceptance | Distinct principals; same-model independence; six frozen roles migrate without loss; missing role fails closed; fleet aggregation |
| **S6** | Office completion, parity, docs, negative evidence, final removal of the three-role-only surface | Every role/field/state exercised; no dead route/API/type; browser evidence; surviving-revision resume and no-old-path-resume |
| **S7** | Real authorized provider run across the topology | Real test/independent verification; no mock-only claim |

The order is deliberate: Triage/Planner/Spec Manager first, then the Supervisor,
then discovery, then implementation/repair, then reviewer fleets.

- S1 is **internal/read-only**: no user-facing claim and no replacement of an
  existing control.
- S2–S5 are **user-facing Office-first** by default: each includes its Office
  surface, every state and real browser acceptance. A slice may instead be
  declared **internal-only**; then it makes no user-facing claim, keeps the old
  UI, and waits for S6. It may not remove a user-facing control early.
- S6 is the user-facing completion/parity slice and removes the old surface only
  after replacement acceptance.
- S7 is the real authorized provider acceptance run.

### 19.2 Cutover rules

- Each slice is atomic: Core code, migration, `.sqlx`, tests, Office, docs,
  parity and evidence in one candidate.
- A schema/route cutover enters `CUTOVER_DRAINING` before the old path is
  removed. No new campaign may use the old path; frozen campaigns keep their
  exact route/policy/definition revisions and continue to completion.
- Drain condition: no non-terminal campaign references the old path. If a frozen
  campaign cannot finish, it is explicitly cancelled/aborted with an audited
  receipt and the operator's decision; it is never silently migrated, restarted
  on the new path or left with a dead reference.
- After draining, the old path is removed. Two distinct tests are recorded:
  (a) a campaign whose frozen revisions **survive** the cutover resumes after
  restart on its exact revisions; (b) a campaign that used the **old path**
  either completes before removal or is explicitly cancelled/aborted with a
  receipt and does **not** resume. A new campaign uses the new path.
- Backfill existing three model-backed roles into explicit route revisions. The
  backfill is visible and audited. No role is left with an implicit default.
- No dual active implementation after a slice's cutover. A temporary
  compatibility window is allowed only inside the slice and is removed before
  the slice is complete.
- A user-facing control is removed only after its replacement Office surface and
  browser acceptance are complete. Otherwise the slice is declared internal-only,
  the old UI remains and no user-facing claim is made until S6. An old control
  that remains during migration is read-only/disabled with a Core reason; it
  must never call a retired path or show invented state.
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
2. **Lead truncation/repair path:** no `AGENTIC_LEAD_*` truncation/repair path
   remains for Triage/Planner/Spec Manager; the old Lead schema/truncation
   repair loop and its typed errors are absent from the Lead route. Historical
   codes are provenance, not live behavior.
3. **Route aliases:** no `repairer → implementer` or
   `reviewer → SemanticReviewer` route alias remains; a load/test proves the old
   alias is absent.
4. **Three-role-only UI:** no Execution Profiles surface offers only Lead,
   Implementer and Semantic Reviewer; the role matrix includes every canonical
   role or explicitly marks a role unavailable with a Core reason.
5. **Replay:** after expiry, after lease release and after campaign terminal, the
   same key returns the prior receipt with `replayed=true` and no new model call;
   a changed canonical digest returns `HANDOFF_DUPLICATE`.
6. **Capability verification:** a provider that declares but does not verify a
   required capability fails with `ROLE_CAPABILITY_UNVERIFIED` and performs no
   model call.
7. **Reviewer role migration:** a frozen plan carrying all six current roles
   (`FUNCTIONAL`, `ARCHITECTURE`, `CODE_QUALITY`, `SECURITY`, `TESTING`,
   `OPERABILITY`) round-trips without loss; an unknown role is rejected.
8. **Role-definition escalation:** a configuration PUT that tries to add a tool,
   widen authority or change the output schema fails with
   `ROLE_DEFINITION_IMMUTABLE`.
9. **No silent fallback:** an unavailable/incapable default route fails with the
   typed blocker and no provider call; a fallback test proves the original route
   is recorded and that fallback exists only on the role/route.
10. **No hidden defaults:** a required field without a default fails validation;
    a field with a default is persisted with its source (`SEEDED_DEFAULT` or
    `POLICY_DEFAULT`); Office shows the source/revision; an environment-only
    value is displayed as a deployment ceiling.
11. **Surviving-revision resume:** a campaign whose frozen revisions survive the
    cutover resumes after restart on its exact revisions; a new campaign uses
    the new path.
12. **No old-path campaign resumes:** a campaign that used the removed old path
    either completed before removal or was explicitly cancelled/aborted with a
    receipt; it does **not** resume, and no new model/tool effect is produced
    from it.
13. **No dead routes:** route inventory, parity check and a 404/negative browser
    test for removed surfaces.
14. **No authority leak:** handoff authority/credential fields are rejected;
    supervisor output cannot mutate; a `lead` principal cannot decide a
    `PROPOSAL_ONLY` supervisor proposal; a model cannot select an unlisted tool.
15. **Reviewer independence:** same model with distinct principals passes; same
    principal/role is rejected; a missing required role fails closed.

The evidence must be produced by the Core lane/verifier, not by this
documentation. A docs-only change cannot satisfy these checks.

## 20. Acceptance criteria

### 20.1 Deterministic

- Role definition/configuration separation: every model-backed role has a
  code-owned definition revision and an explicit route; missing/disabled/stale/
  unverified/incapable routes fail closed; no silent substitution; a PUT that
  tries to change authority/tool pack/output schema/definition revision fails.
- Capability verification: declared-but-unverified required capability fails
  with `ROLE_CAPABILITY_UNVERIFIED`; verified capability with metadata passes;
  output bound is provider-derived.
- Liveness semantics: a long non-streaming model call is not failed by elapsed
  time while its transport is alive and Core/Worker heartbeat is present; a long
  build/tool with no output is not failed while the Worker process is alive;
  a streaming call uses `streaming_model_guard_secs` only when
  `verified.streaming=true` and resets on provider chunks; a dead transport or
  process is reconciled/cancelled. There is no fixed model-request deadline,
  schema/truncation retry count or output-token product cap.
- Handoff: valid/invalid schema, unknown fields, authority fields, role edges,
  session/principal mismatch, parent cycle, lease fencing, path/risk/assurance
  echo, size, expiry, duplicate/replay and corruption.
- Replay: same key after expiry, lease release and campaign terminal returns the
  prior receipt with `replayed=true` and no new call; a retired edge with still-
  recognized role/task values replays; a removed role/task enum returns a typed
  error without replay; modified canonical payload conflicts.
- Tool pack consistency: role→edge→pack matrix; every cited pack defined; Planner
  cannot emit explore/research; no role emits without `handoff-emit`.
- Lead purity: no planning/spec/implementation/review output; routing only; no
  `AGENTIC_LEAD_*` truncation/repair path.
- Supervisor: read-only tools; one decision; finding evidence; Core
  applies/rejects; `PROPOSAL_ONLY` rejects a Lead decision; `REPLAN` requires a
  Planner receipt; `ESCALATE`/`ABORT` owner-confirmed; max interventions,
  cooldown, dedupe, pause modes, no-progress hard stop.
- Independence: same model/different principal accepted; same principal/role
  rejected; missing reviewer role fails closed.
- Reviewer migration: all six frozen roles round-trip without loss; unknown role
  rejected.
- Concurrency: one writer/path; parallel reviewers; queue bounds; handoff depth;
  no deadlock/cycle.
- Cancellation/recovery: operator cancel, policy revoke, immediate pause,
  provider crash, Core restart, lease TTL/renewal/fencing, no orphan
  session/handoff; surviving-revision campaign resume and no old-path resume.
- Defaults/sources: every default in `agent_runtime_policy`/`supervisor_policy`
  has a `SEEDED_DEFAULT` or `POLICY_DEFAULT` source; a field with a default does
  not fail when absent; a required field without a default fails; a missing
  `source_manifest` entry fails validation; conflicting sources choose the
  strictest value; an explicit value never widens a deployment ceiling.
- Persistence: revisions immutable; `(role_id, revision)` unique; backfill
  explicit; replay idempotent; `.sqlx` metadata current.
- Office component tests per slice: every field/state/control; no hidden value;
  read-only role definition; unsupported/unverified route disables start; every
  action calls Core; owner-only supervisor decision.

### 20.2 Real

- A real authorized campaign uses at least `lead`, `triage`, `planner`,
  `spec_manager`, `implementer`/`repairer`, `reviewer` and `supervisor` in
  distinct identities/sessions, with at least two different routes and one
  same-model independent reviewer pair.
- The supervisor detects a seeded loop/wrong-direction repair, proposes an
  intervention, and Core applies or escalates it without granting authority; a
  `PROPOSAL_ONLY` decision by the Lead principal is rejected.
- A route/capability failure or declared-but-unverified capability is shown and
  fails closed; no fallback is silently used.
- Office browser journeys for each S2–S5 slice at 1440, 834 and 390 px in EN and
  ES cover the complete state set in §13.2, including loading, empty, error,
  unauthorized, stale revision, validation, unsupported/unverified capability,
  route unavailable, role-definition immutable, replay, handoff expiry,
  lease fencing, proposal/owner decision, applied/rejected/expired, pause,
  no-progress hold, cancellation, recovery and internal-only.
- A frozen surviving-revision campaign resumes after draining/restart on its
  exact revisions; an old-path campaign completes or is cancelled/aborted with a
  receipt and does not resume; a new campaign uses the new path.
- A long non-streaming model call and a long build/tool with no output are not
  failed by elapsed time while transport/process liveness and heartbeat are
  present; a dead transport/process is reconciled.
- Independent verification and the deterministic Quality Gate remain the
  acceptance authority. This contract is not acceptance evidence.

### 20.3 Negative

- The old Lead planning/specification path and the `AGENTIC_LEAD_*`
  truncation/repair path are absent after cutover.
- The three-role-only UI, role-to-route aliases and early-removed user-facing
  controls are absent; surviving-revision campaigns were resume-tested and no
  old-path campaign resumes after draining.
- A configuration PUT cannot escalate authority/tool pack/output schema or
  definition revision.
- A `REPLAN` without a Planner WorkGraph receipt is rejected; Core/supervisor
  cannot author or persist a WorkGraph.
- A declared-but-unverified capability cannot dispatch.
- A long non-streaming call/transport-alive or long no-output build/process-alive
  is not failed by elapsed time; a streaming call with no provider event is
  reconciled, not treated as progress.
- A replayed handoff after expiry/lease release/terminal campaign does not make a
  new model call.
- No hidden default, silent fallback, dead route, decorative action or
  model-granted authority remains.
- A reviewer cannot approve its own work; a supervisor cannot mutate state; the
  Lead cannot decide a `PROPOSAL_ONLY` proposal.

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
