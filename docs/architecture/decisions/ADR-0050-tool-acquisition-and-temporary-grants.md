---
id: ADR-0050
status: Accepted
date: 2026-11-26
owner: product-owner
supersedes: null
partial_supersession: null
---
# ADR-0050: Tool acquisition, trusted catalog and temporary grants

**Status:** Accepted — 2026-11-26. The Owner explicitly decided the class
dispositions in this ADR during S2d. Implementation status is stated below; an
accepted decision is not evidence that every follow-up (notably the Office
surface) is complete.

**Extends:** [ADR-0034](ADR-0034-model-capability-telemetry-and-agent-scope.md),
[ADR-0037](ADR-0037-agent-topology-context-and-composition.md),
[ADR-0044](ADR-0044-core-mediated-mcp-tool-gateway.md) and
[ADR-0049](ADR-0049-per-role-agents-and-operation-supervision.md).

## Context and problem

S2c introduced a persisted per-Campaign/role V3 tool pack
(`agent_v3_tool_packs`) and a V3 Worker path. The pack fixes the requested tool
names for one frozen ActionSpec, but it does not answer four separate
questions:

1. Which tool sources exist and which of them may the Factory trust at all?
2. Which capability classes has the Owner delegated to automatic acquisition?
3. What exact, temporary authority did Core issue for one attempt, and how does
   the Worker prove that authority before executing?
4. What happens when the frozen plan needs a tool that the pack does not
   contain: auto-acquire, ask the Owner, replan, or fail closed?

The interim claim handler also replaced the V3 pack's gateway tool list with the
whole Implementer gateway catalog. That made the model see tools it had never
been granted and collapsed the distinction between "known to Core" and
"authorized for this attempt". S2d removes that path and supplies the single
compiler every caller must use.

The product is still `TRUSTED_LOCAL` under
[ADR-0035](ADR-0035-sec01-accepted-risk-scope.md). Auto-acquiring
`EXECUTE_ARBITRARY` therefore raises the blast radius inside an already trusted
local boundary. It does not create isolation and it does not authorize network,
secrets or external delivery effects.

## Decision drivers and invariants

- **Core alone issues authority.** A model may propose a tool need. It cannot
  register a source, change a policy, mint a grant, widen a scope or select a
  tool outside its compiled session set.
- **Trust is a one-time Owner decision per source.** Registering a new MCP
  server is separate from granting a tool. An unregistered or untrusted source
  never auto-grants, even for a class the Owner has otherwise delegated.
- **Every execution has an exact grant.** A grant is bound to the Campaign,
  role, session, attempt, WorkUnit, tool, source, capability class and scope.
  It has a short TTL and an auditable lifecycle.
- **No global tool list reaches a model.** The session view is the intersection
  of the frozen pack, the trusted catalog, ACTIVE grants and scope.
- **Replanning precedes blocking.** A missing tool is replanned by the
  Lead/Planner up to a bounded count; only then does the request escalate.
- **The external effect keeps its own authorization.** A grant for an
  `EXTERNAL_SIDE_EFFECT` tool authorizes the tool call only. Delivery, PR and
  merge authorization remain unchanged.
- **Deterministic control, bounded model judgment.** Classification, catalog
  eligibility, class disposition, scope, TTL, grant issuance and replan limits
  are `DETERMINISTIC`. A model may propose the need and the reason; Core decides.

## Decision

### 1. Persisted, revisioned acquisition policy

Core persists `agent_tool_grant_policy_revisions` per scope
(`DEPLOYMENT` or `CAMPAIGN`) with a current/default head and an append-only
audit. Each revision contains:

| Field | Default | Meaning |
|---|---|---|
| `enabled` | `true` | Disabling acquisition fails V3 dispatch closed |
| `trusted_sources` | `core`, `workspace`, `context7`, `github-read`, `playwright` | Catalog source ids the policy trusts |
| `auto_grant_classes` | all classes except `NETWORK`/`SECRETS` | Core may issue without Owner involvement |
| `owner_grant_classes` | `NETWORK`, `SECRETS` | Only an explicit Owner decision issues a grant |
| `max_grants_per_attempt` | `8` | Hard per-attempt grant count |
| `grant_ttl_secs` | `900` | Default grant lifetime |
| `max_ttl_secs` | `3600` | Hard TTL ceiling |
| `max_replans_before_escalation` | `2` | Replans before Owner escalation |
| `on_missing_tool` | `AUTO_GRANT_THEN_REPLAN` | Missing-tool behavior |
| `source_manifest` | field-level provenance | `SEEDED_DEFAULT` or `OWNER` per field |

The class sets must be disjoint and together cover every capability class.
There is no implicit disposition. `NETWORK` and `SECRETS` are the only
Owner-granted classes.

### 2. Trusted catalog

`agent_tool_catalog_sources` records `CORE`, `ADAPTER` and `MCP_SERVER`
sources. Registration always creates an untrusted source. A separate,
append-only-audited Owner action marks it trusted once; trust cannot be
withdrawn in place (a new source identity is required). `trusted_sources` in a
policy is a second gate: even a trusted source is unusable unless the effective
policy names it.

`agent_tool_catalog_entries` records the tool id, source, capability class,
read-only/side-effect flags, validated JSON Schema and digest, default scope,
permitted roles and enabled state. Entries are immutable and never deleted.
Invalid schema, unknown roles or unknown sources fail registration.

An entry from a new/untrusted source cannot auto-grant. Once the source is
trusted and named by the policy, its tools follow their class disposition; this
keeps server trust a single decision instead of a per-tool escalation.

### 3. Temporary grants

`agent_tool_grants` contains `grant_id`, Campaign, operation, role, session,
attempt, WorkUnit, tool, source, class, scope, policy revision,
`issued_by = CORE`, issue/expiry timestamps, `ACTIVE/CONSUMED/EXPIRED/REVOKED`
state, request/Owner-request linkage, transition timestamps and a digest over
the immutable fields. Identity fields are immutable; only the one-way state
transitions are allowed. Every issuance, revocation, expiry and gateway use is
audited.

Grants are short-lived and scoped:

- `WRITE_SCOPED` uses the **exact frozen WorkGraph/plan unit paths**, not the
  broad project configuration. The project boundary (for example `.`) is only
  the outer limit. `../secret`, absolute paths, `.git` and paths outside the
  boundary are rejected at issuance.
- `EXECUTE_FROZEN` contains the exact frozen check argv.
- `EXECUTE_ARBITRARY` is bound to the live lease/WorkUnit, without network or
  secret access. It may run arbitrary argv only inside that sandbox/lease.
- `MCP_READONLY` keeps the Core-mediated gateway and repository scope.
- `NEW_MCP_SERVER` still requires the source to be registered/trusted.
- `EXTERNAL_SIDE_EFFECT` grants the tool call only; delivery authorization is
  separate.
- `NETWORK` and `SECRETS` require an approved Owner request.

### 4. Missing-tool resolution

A tool request names either an exact tool id or a capability class plus a
reason and requested scope. Core resolves deterministically:

1. search the trusted, enabled catalog for the exact tool or a deterministic
   capability match;
2. if the class is auto-granted, the source is trusted by catalog and policy,
   the role is allowed and the scope is legal, issue a grant;
3. if the class is Owner-granted, create a non-blocking Owner request
   (`OWNER_PENDING`) and leave the other tools usable;
4. if the tool does not exist or the policy says `REPLAN_THEN_ESCALATE`, record
   `REPLAN_REQUIRED` up to the bound;
5. after the bound, record `ESCALATED` with a typed reason instead of silently
   blocking;
6. `BLOCK` blocks immediately without replanning.

The model only proposes the need. Lead/Planner replanning is a Core-recorded
state; the model cannot reset the counter, approve the Owner request or extend
the TTL.

### 5. One session compiler

`compile_session_tools` is the only function that produces a model/Worker tool
view. It intersects the frozen pack, the trusted enabled catalog, the ACTIVE
grants bound to the exact attempt, role policy and trusted-source policy.
Anything else is recorded as a typed denial. `gateway_call` is present only if
at least one gateway tool survives; a V3 pack with no gateway tool never
receives the whole gateway catalog.

The Worker receives the compiled local tools, gateway summaries and grant
projections. Before a local call it revalidates the exact grant (attempt,
WorkUnit, TTL, class, path/argv). Before a gateway call it sends the `grant_id`;
Core revalidates the grant against the live Worker lease, attempt, tool, TTL and
scope. A forged grant, a grant from another attempt/session, a revoked/expired
grant or a forged tool identity is rejected. The claim handler keeps S2c's
live-gateway and GitHub-repository-scope intersection as the final runtime gate
and prunes any grant whose tool did not survive it, so the Worker never receives
an authority for a tool it cannot see.

### 6. APIs and Office

Core exposes authenticated policy get/put/reset/audit, catalog source/entry
registration and trust, grants list/get/revoke, acquisition requests,
missing-tool resolution and pending Owner requests. DTOs are ts-rs types.
CSRF and origin checks reuse the global device-session middleware; the bearer
operator token remains the local owner credential.

Office UI is **not** part of S2d. The owner-facing acquire/trust/approve surface
is S6b and must consume these Core operations; it must not invent grants or
display unbacked trust.

## Alternatives considered

- **Keep the whole role catalog visible and rely on runtime denial.** Rejected:
  it leaks tool identities, encourages out-of-pack calls, and cannot prove an
  exact per-attempt authority.
- **Issue permanent grants at pack freeze.** Rejected: TTL and per-attempt
  binding are the point; permanent grants turn a plan into standing authority.
- **Let the model select tools or authorize a new MCP server.** Rejected:
  model output never grants authority.
- **Require the Owner to list every file for `WRITE_SCOPED`.** Rejected: the
  frozen unit paths are already the precise engineering intent; the project
  boundary supplies the limit without extra Owner toil.
- **Escalate directly on a missing tool.** Rejected: a bounded replan is
  cheaper and keeps routine gaps inside the agentic loop.

## Consequences and residual risks

- **`EXECUTE_ARBITRARY` inside TRUSTED_LOCAL** is intentionally auto-granted by
  the Owner decision. The lease/sandbox, path/argv scope, absence of network and
  secrets, TTL and audit bound it, but it is not isolation. This risk is
  accepted only for the current `TRUSTED_LOCAL` product; isolated dispatch
  remains fail-closed and is not improved by this ADR.
- **`EXTERNAL_SIDE_EFFECT` auto-grant** may call a write-capable tool. The grant
  does not bypass delivery/PR/merge authorization; that path revalidates its own
  evidence and credentials.
- **Prompt injection** can make a model propose a dangerous tool. Core's class,
  source, role, scope and TTL checks decide; proposals are recorded with their
  reason and can be denied.
- Auto-granted sources widen the catalog over time. Trust is one-way and
  audited; adding a source is still an explicit Owner action.
- A policy revision can change while an Owner request is pending. Approval
  fails closed with `AGENT_TOOL_POLICY_REVISION_CHANGED` rather than silently
  applying the new policy to an old decision.

## Verification

Deterministic tests cover: the default class split (only `NETWORK`/`SECRETS`
Owner-granted); auto-grant of `WRITE_SCOPED`, `EXECUTE_FROZEN`,
`EXECUTE_ARBITRARY` (within lease) and `MCP_READONLY`; `EXTERNAL_SIDE_EFFECT` not
bypassing delivery; an untrusted/new MCP source not auto-granting; a trusted
source auto-granting by class; exact TTL/expiry; unit-path vs project-boundary
scope with `../secret` rejection; a grant from another attempt/session rejected;
a forged grant id rejected; a tool absent from the pack never reaching the
Worker; missing tool replanning before escalation; V3 pack projection; and the
API auth/CSRF/typed-error surface. No paid inference is required.

## Follow-ups

- S6b: Office acquire/trust/approve/revoke surface and parity matrix.
- Optional provider/MCP schema discovery that still registers through the same
  trusted-catalog path.
- Policy-driven per-role class restrictions if real Campaigns show a need; the
  current defaults are deployment-wide.
