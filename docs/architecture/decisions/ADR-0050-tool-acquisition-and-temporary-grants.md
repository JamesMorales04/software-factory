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
[ADR-0035](ADR-0035-sec01-accepted-risk-scope.md). Executing arbitrary argv
would raise the blast radius inside an already trusted local boundary if a
Worker transport existed. It does not create isolation and it does not authorize
network, secrets or external delivery effects. Because the current Worker has no
`exec` transport, this revision keeps `EXECUTE_ARBITRARY` Owner-gated instead of
advertising an effect that cannot run.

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
| `auto_grant_classes` | all classes except `NETWORK`, `SECRETS` and `EXECUTE_ARBITRARY` | Core may issue without Owner involvement |
| `owner_grant_classes` | `NETWORK`, `SECRETS`, `EXECUTE_ARBITRARY` | Only an explicit Owner decision issues a grant |
| `max_grants_per_attempt` | `8` | Hard per-attempt grant count |
| `grant_ttl_secs` | `900` | Default grant lifetime |
| `max_ttl_secs` | `3600` | Hard TTL ceiling |
| `max_replans_before_escalation` | `2` | Replans before Owner escalation |
| `on_missing_tool` | `AUTO_GRANT_THEN_REPLAN` | Missing-tool behavior |
| `source_manifest` | field-level provenance | `SEEDED_DEFAULT` or `OWNER` per field |

The class sets must be disjoint and together cover every capability class.
There is no implicit disposition. `NETWORK` and `SECRETS` are Owner-granted
because they expose external or secret authority. `EXECUTE_ARBITRARY` is
**temporarily** Owner-gated as a follow-up correction: the catalog and grant
machinery understand the class, but the current Worker exposes no `exec`
transport, so announcing it as auto-grantable would promise an effect the
Worker cannot perform. It becomes auto-grantable only when a lease-bound,
no-network/no-secret `exec` tool is implemented and tested.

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
- `EXECUTE_ARBITRARY` is designed to be bound to the live lease/WorkUnit,
  without network or secret access, but is currently Owner-gated until a Worker
  `exec` transport exists. It may never run arbitrary argv outside that
  sandbox/lease.
- `MCP_READONLY` keeps the Core-mediated gateway and repository scope.
- `NEW_MCP_SERVER` still requires the source to be registered/trusted.
- `EXTERNAL_SIDE_EFFECT` grants the tool call only; delivery authorization is
  separate.
- `NETWORK`, `SECRETS` and `EXECUTE_ARBITRARY` require an approved Owner request.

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
   `REPLAN_REQUIRED`; create, admit and dispatch a Planner replan handoff
   (`task=plan`) to the Campaign's active Planner session. A per-request
   dispatch token lease (CAS) fences concurrent resolutions so exactly one may
   create the handoff; the request carries the real handoff id and is fenced
   against a second open replan;
5. the production Core path claims/runs the handoff through the existing
   `run_planner` runtime with the configured `ConfiguredAgentProvider`, records
   the Planner verdict, completes the handoff and marks the tool request
   `RESOLVED` (`REPLAN_COMPLETED`). Completion and request resolution are one
   transaction, so a COMPLETED handoff can never leave a REPLAN_REQUIRED request
   that would pay for a second Planner call; a later resolution reuses the
   COMPLETED handoff. The runner transitions the real handoff state machine
   (DISPATCHED → ACCEPTED → RUNNING → COMPLETED/FAILED); the state-guarded claim
   means a concurrent runner observes the claim instead of starting a second
   model call;
6. without a master key, active Planner session, executable Planner route, a
   matching frozen route revision or a decryptable/chat-completions provider
   credential, Core fails closed with `REPLAN_RUNNER_UNAVAILABLE` and escalates
   immediately rather than leaving a `DISPATCHED` handoff waiting. A runner/
   model failure transitions the handoff to FAILED and escalates the request
   with `REPLAN_RUNNER_FAILED`. `ESCALATED` is terminal. Startup reconciliation
   resolves COMPLETED handoffs whose request was not yet resolved, escalates
   FAILED/EXPIRED ones with `TOOL_REPLAN_EXPIRED`/`TOOL_REPLAN_ESCALATED`, and
   completes a RUNNING handoff that has a paid, VALID verdict instead of
   discarding the result. The deterministic test lane uses `FakeAgentProvider`
   through the same runner;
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
Policy writes, source/entry registration and trust, grant revocation and
Owner request decisions require a **real browser device session plus CSRF**; a bearer-only operator
request is rejected with `OWNER_DEVICE_SESSION_REQUIRED`. The bearer token
remains an operator credential, not an Owner identity. `NETWORK`, `SECRETS` and
`EXECUTE_ARBITRARY` cannot be moved to `auto_grant_classes` by any policy
revision; the validator rejects such a write.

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

- **The replan runner is wired through the configured provider** and the real
  handoff state machine. Completion+request resolution is atomic, a COMPLETED
  handoff is reused, and startup reconciliation repairs crash windows. If
  provider configuration or the model call fails, the request escalates with
  `REPLAN_RUNNER_FAILED`; it never stays waiting. The replanned WorkGraph is
  durable as a validated role verdict but applying it to an already-materialized
  running Campaign remains a runtime follow-up.
- **`EXECUTE_ARBITRARY` inside TRUSTED_LOCAL** is currently Owner-gated because
  no Worker `exec` transport exists. The grant/scope design remains lease-bound,
  without network or secrets, but it is not advertised as auto-grantable until
  the tool is real. It is not isolation; isolated dispatch remains fail-closed
  and is not improved by this ADR.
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

Deterministic tests cover: the default class split (`NETWORK`, `SECRETS` and
`EXECUTE_ARBITRARY` Owner-granted); auto-grant of `WRITE_SCOPED`, `EXECUTE_FROZEN`
and `MCP_READONLY`; `EXECUTE_ARBITRARY` Owner-gated without a Worker transport;
`EXTERNAL_SIDE_EFFECT` not bypassing delivery; an untrusted/new MCP source not
auto-granting; a trusted source auto-granting by class; exact TTL/expiry and
revocation; unit-path vs project-boundary scope with `../secret` rejection; a
grant from another attempt/session rejected; a forged grant id rejected; a tool
absent from the pack never reaching the Worker; missing tool replan creating,
dispatching and fake-executing a Planner handoff, a repeated request reusing the
open handoff, concurrent resolutions producing exactly one handoff, a second
failure escalating, and a missing production consumer escalating with
`REPLAN_RUNNER_UNAVAILABLE`; a catalog/grant-resolvable tool never dispatching a
replan or model; V3 pack projection; bearer-only rejection for every
Owner-sensitive write; attempts to move NETWORK/SECRETS/EXECUTE_ARBITRARY to
auto-grant being rejected; a NETWORK payload with an extra key being rejected;
and the API auth/CSRF/typed-error surface. No paid inference is required.

## Follow-ups

- S6b: Office acquire/trust/approve/revoke surface and parity matrix.
- Optional provider/MCP schema discovery that still registers through the same
  trusted-catalog path.
- Policy-driven per-role class restrictions if real Campaigns show a need; the
  current defaults are deployment-wide.
