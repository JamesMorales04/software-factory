---
id: ADR-0049
status: Proposed
date: 2026-11-25
owner: product-owner
supersedes: null
---
# ADR-0049: Per-role agents and read-only operation supervision

**Status:** Proposed — 2026-11-25. This ADR requires Product Owner
ratification before it becomes binding. It does not claim that the topology is
implemented.

**Partial supersession of:** [ADR-0037](ADR-0037-agent-topology-context-and-composition.md),
decision 2 (the canonical role roster and the Lead/Director and Operation
Manager definitions) and the current implementation choice that Triage,
Planner and Spec Manager are bounded Lead structured calls. The remaining
ADR-0037 decisions, including deterministic `ParticipantPlan` compilation,
context handling, repair, spec projection, owner charter and the 2026-11-09
reviewer-independence amendment, remain in force.

**Extends:** [ADR-0033](ADR-0033-provider-agnostic-review-and-bounded-autonomy.md),
[ADR-0034](ADR-0034-model-capability-telemetry-and-agent-scope.md),
[ADR-0037](ADR-0037-agent-topology-context-and-composition.md),
[ADR-0038](ADR-0038-owner-charter-and-delegated-autonomy.md) and
[ADR-0044](ADR-0044-core-mediated-mcp-tool-gateway.md).

## Context and problem

The current Rust product has three model-backed execution roles: `Lead`,
`Implementer` and `SemanticReviewer`. Office exposes exactly those three
routes. Planner, Semantic Triage and Spec Manager are bounded structured calls
made by the Lead, and their outputs are validated by Core. The Repairer reuses
the Implementer route, the Reviewer reuses the Semantic Reviewer route, and
Explorer/Librarian discovery does not have its own model route. The
`factory-supervisor` executable is a deterministic integration process, not a
semantic supervisor.

That shape keeps the first vertical path small, but it couples unrelated
responsibilities to one Lead route and one Lead context. It makes the following
hard to express or audit:

- a distinct provider/model, thinking level and technical bounds per role;
- a Lead that routes work without also planning, specifying, implementing or
  reviewing it;
- independent reviewer identities that may legitimately use the same model;
- a read-only operation supervisor that observes the whole campaign and
  questions the Lead without acquiring authority;
- a complete, visible configuration surface where no limit or route is hidden;
- fail-closed behavior when a selected model cannot produce the required
  structured output, call the required tools or hold the required context.

The Product Owner has asked for each role to have a configurable model, for the
Lead to coordinate rather than perform specialist work, and for a separate
supervisor that diagnoses and proposes but never authorizes. This ADR records
the target topology and its boundaries. The concrete envelopes, policies and
state transitions are in the
[agent roles, handoffs and supervision contract](../../contracts/agent-roles.md).

## Decision drivers and invariants

- **Core remains the only authority.** Core owns identity, leases, budgets,
  authorization, risk, candidate acceptance, Quality Gate decisions and
  external effects. A model never grants authority or selects a tool outside
  its compiled pack.
- **One role, one accountable identity.** Every model-backed role runs in an
  identified session with an authenticated principal, its own context and its
  own compiled tool pack. Roles do not call each other out of band.
- **Core mediates every handoff.** A handoff is a typed, versioned, validated
  envelope. Core accepts, dispatches, completes, rejects or cancels it.
- **Separation of duties is observable.** The Lead cannot author a plan, spec,
  change or review. The Supervisor cannot mutate state. Reviewers cannot write.
  Implementers and Repairers write only inside their lease.
- **Independence is identity-based.** Reviewer independence comes from a
  distinct configured identity, session and authenticated principal, not from
  provider/model diversity. Same-model reviewers remain independent when their
  principals and sessions differ.
- **No hidden defaults.** Every role route, model, thinking level, limit,
  timeout, retry behavior, concurrency bound, fallback and supervisor trigger is
  persisted, versioned, visible in Office and bound to an exact revision. A
  deployment ceiling may narrow a value; it may not silently replace it.
- **Fail closed on capability mismatch.** If a model does not support the
  required structured output, tools, context or transport, Core refuses the
  dispatch with a typed blocker. There is no silent substitution.
- **Telemetry is not authority.** Token, time, retry and cost counts are
  telemetry. The deterministic no-progress breaker is the automatic stop, not a
  productivity quota (ADR-0034).

## Decision

1. **Core-mediated role topology.** Core compiles a deterministic
   `ParticipantPlan` and activates only the roles that plan requires. Each
   activation binds role, specialization, identity, principal, session,
   provider/model route revision, tool pack revision, context policy, allowed
   paths, output schema and lease. A model cannot invent a participant, widen a
   tool pack or change its route.

2. **Canonical roles and separation of duties.**

   | Role | Type | Authority | Typed output |
   |---|---|---|---|
   | `lead` (Lead Coordinator) | model-backed coordinator | Route and escalate only; no artifact authorship | `factory.routing_decision.v1` |
   | `triage` | HYBRID | Propose request kind, route, assurance, stack and unknowns; Core applies floors | `factory.triage_decision.v1` |
   | `planner` | model-backed | Propose a WorkGraph; Core validates and freezes it | `factory.work_graph.v1` |
   | `spec_manager` | model-backed | Propose a specification revision; Core freezes it | `factory.spec_draft.v1` |
   | `explorer` | model-backed, read-only | Produce bounded repository evidence | `factory.evidence_pack.v1` |
   | `librarian` | model-backed, read-only | Produce ranked, sourced knowledge | `factory.knowledge_pack.v1` |
   | `implementer` | model-backed writer | Write only inside its WorkUnit lease | `factory.change_set.v1` |
   | `repairer` | model-backed writer | Write only inside a repair lease bound to the rejected candidate | `factory.change_set.v1` |
   | `reviewer` (fleet) | model-backed, read-only | Propose a verdict; Core aggregates receipts | `factory.review_receipt.v1` |
   | `supervisor` (Supervisor / Operation Manager) | HYBRID, read-only | Diagnose and propose an intervention; Core decides and applies | `factory.supervision_finding.v1` and `factory.intervention_proposal.v1` |
   | `verifier` | deterministic | Execute frozen checks and return objective results | `factory.verification_receipt.v1` |
   | `integrator` | deterministic | Integrate exact candidates under Core policy | `factory.integration_receipt.v1` |
   | `spec_publisher` | deterministic | Create or update authorized issue/kanban projections | `factory.publication_receipt.v1` |
   | `delivery` | deterministic | Perform authorized PR/merge effects | `factory.delivery_receipt.v1` |
   | `cheap_ops` | deterministic interpreter | Interpret bounded output; no authority | `factory.ops_interpretation.v1` |

   The `reviewer` role has a required `reviewer_role` specialization (for
   example `semantic`, `security`, `architecture`, `rust`, `office`, `tests`,
   `delivery_policy` or `docs`). The legacy label `SemanticReviewer` maps to
   `reviewer` with the `semantic` specialization until the cutover removes the
   label.

   `Director` remains the owner-level portfolio projection in Office. It is not
   a separate model role. `Operation Manager` is the display name of the
   `supervisor` role. The existing `factory-supervisor` executable is the
   deterministic Integrator and is not this role; the name collision is called
   out explicitly so no implementation silently equates them.

3. **The Lead is a pure coordinator.** The Lead may read Core state, choose the
   next role from the Core state machine, emit a typed routing handoff and
   escalate. It may not plan, decompose work into executable units, author or
   change a specification, write code, review a candidate, approve a gate,
   change risk, or grant a lease/budget. If the next step is ambiguous, the Lead
   routes to Triage or escalates; it does not decide the ambiguity itself.
   Core may run the routing state machine without a model call when the next
   transition is unambiguous.

4. **The Supervisor is a read-only HYBRID diagnostician.** The Supervisor has
   its own identity, session, context, read-only tool pack and model route. It
   observes bounded campaign telemetry, handoffs, attempt history, review
   blockers, repair history and no-progress signals. It emits a
   `SupervisionFinding` and an `InterventionProposal` whose decision is one of
   `CONTINUE`, `RETRY`, `REPLAN`, `ESCALATE`, `PAUSE` or `ABORT`. Core validates
   the proposal against `supervisor_policy` and applies or rejects it. The
   Supervisor never mutates campaign state, writes artifacts, approves a
   candidate, grants authority, changes policy or calls another agent. The
   deterministic no-progress breaker remains the hard stop.

5. **One route per role, with explicit defaults.** A role executes only through
   a persisted `role_route` revision for that role. The revision records
   provider, model, base URL override, thinking/reasoning, technical limits,
   declared capabilities, enabled/default state, fallback and revision
   provenance. A missing, disabled, stale or capability-incompatible route is a
   typed fail-closed blocker. No model or environment variable may silently
   substitute another route.

6. **Core-mediated handoffs.** Every cross-role request uses
   `factory.handoff.v1`. The envelope carries the campaign, operation, from/to
   role and principal, session, task, typed inputs, constraints, expected output
   schema, lease, evidence references, context manifest, correlation identity
   and idempotency key. Core validates schema, role edge, session/principal
   ownership, lease, path scope, tool pack, output schema, size and expiry
   before dispatch. The target returns an output that Core decodes strictly and
   validates against the expected schema and domain policy. An agent cannot mark
   its own handoff complete or attach authority fields.

7. **Reviewer independence is identity-based.** Each required reviewer role is
   staffed by a distinct configured identity with its own session and
   authenticated principal. Core derives the principal and reviewer role from
   trusted configuration and rejects a receipt whose principal or role does not
   match. Two reviewers using the same provider/model are independent when their
   principals and sessions differ. If the deployment cannot staff every
   required reviewer role, Core fails closed with
   `REVIEWER_INDEPENDENCE_REQUIRED`; it never silently reduces the plan.

8. **Complete configuration with no hidden limits.** Office exposes the full
   role matrix, route, model, thinking, technical limits, timeouts, bounded
   schema/truncation repairs, concurrency, fallback, supervisor triggers,
   intervention limits, pause mode, cooldown and no-progress values. Every
   effective value shows its source (`EXPLICIT`, `ROLE_DEFAULT`,
   `PROVIDER_DEFAULT`, `DEPLOYMENT_CEILING`) and the exact revision. A value
   that is read-only must still be visible with its source. Saving creates a new
   immutable revision; an active campaign keeps the revisions it froze.

9. **Fail closed on capability and transport mismatch.** Before dispatch, Core
   validates the selected route against the role's required capabilities and
   the deployment ceilings. Missing structured output, tool calls, context
   window, transport or provider availability produces a typed
   `ROLE_CAPABILITY_*` or `ROLE_ROUTE_*` blocker. Capability, schema and
   authority errors are never retried on another route. An explicitly
   configured fallback is a separate visible revision; it is disabled by
   default, must independently satisfy the role capabilities, and every use is
   recorded. There is no silent fallback.

10. **Durability and Office parity.** Core persists role definitions, route
    revisions, runtime and supervisor policies, sessions, handoffs, receipts,
    verdicts and per-role usage. Office projects the role graph, session
    identity, handoff ledger, supervisor findings/proposals and the complete
    configuration. Every control invokes an authenticated Core operation; no
    view derives authority from a model or invents state. SQLx migrations and
    offline metadata are required.

11. **Partial supersession, not historical rewriting.** ADR-0037 decision 2 is
    amended as described above. Its decision 3 remains HYBRID triage, but Triage
    becomes its own agent rather than a bounded Lead call. The Lead
    structured-output section of the
    [agentic flow contract](../../contracts/agentic-flow.md) remains the current
    implementation until the cutover; the new contract defines the target. The
    ADR-0037 context, deterministic composition, repair, spec projection, owner
    charter and reviewer-independence invariants continue.

## Consequences

- The topology becomes more explicit and more configurable. A route change is a
  visible revision rather than a prompt edit or an environment-only default.
- A campaign may use more model calls and more durable records. Cost and latency
  are telemetry; resource governance and the no-progress breaker remain.
- The Lead becomes cheaper and less powerful by design. Specialist roles gain
  their own routes and contexts. A deployment can use different models for
  planning, implementation, review and supervision without changing Core code.
- A supervisor finding is not a state change. It becomes one only through a
  Core-validated decision, and `ESCALATE`/`ABORT` remain owner-confirmed.
- Existing three-route profiles and bounded Lead planning calls remain current
  behavior until each cutover slice lands. During that period the new contract
  is a target, not a description of the running product.
- Configuration sprawl is a real risk. The contract therefore requires
  revisioned defaults, validation, a visible source for every effective value
  and a parity/negative-evidence gate for each retired path.

## Alternatives considered

- **Keep the three routes and add prompts per role.** Rejected. It cannot give
  each role its own identity, session, context, tool pack and route, and it
  keeps planning/specification coupled to the Lead.
- **Let a model choose roles, tools or routes.** Rejected. It would grant
  authority to model output and break the Core boundary.
- **Use the Lead as the supervisor.** Rejected. The Lead routes the work and can
  be biased by its own plan; the supervisor must be a separate identity and
  session that can question the Lead.
- **Make the supervisor deterministic only.** Rejected as the only mechanism.
  Deterministic no-progress supervision remains the hard stop, but semantic
  diagnosis of a wrong direction, repeated repair or specification ambiguity
  needs bounded model judgment.
- **Require different models for reviewer independence.** Rejected. Independence
  is identity/session/principal-based; model diversity is an observation, not a
  gate.
- **Allow silent fallback for availability.** Rejected. A silent fallback hides
  which model produced a decision and can violate structured-output or
  tool-capability requirements.
- **Use an external agent-harness orchestrator.** Rejected. It would introduce a
  second orchestrator and conflict with Core ownership and service placement.

## Verification

The target is verified only by the checks in the
[agent roles contract](../../contracts/agent-roles.md), including:

- deterministic role-route and capability validation, handoff schema/authority
  tests, Lead purity tests, supervisor non-mutation tests, identity-based
  reviewer independence and crash/cancel/recovery tests;
- Office component and real-browser tests for the role matrix, handoff ledger,
  supervisor proposals and every configuration state;
- negative evidence that the old Lead planning/specification path, the
  role-to-route aliases and the three-role-only UI are gone after cutover;
- candidate-bound evidence. No test, screenshot or model output in this ADR
  grants acceptance.

This ADR is documentation only. At the current candidate no per-role agent
registry, route table, handoff ledger, supervisor role or Office matrix exists.
The existing code still exposes three model-backed roles and bounded Lead
structured calls.

## Supersession

This ADR does not supersede ADR-0037 wholesale. It changes only the role roster
and Lead/Operation Manager definitions in decision 2, and the current
implementation choice that Triage, Planner and Spec Manager are bounded Lead
calls. ADR-0037 remains the authority for deterministic participant
composition, context handling, repair, spec projection and the owner charter.
The 2026-11-09 reviewer-independence amendment is preserved and extended to
per-role sessions and handoffs.

## Owner decisions required before implementation

1. Ratify this ADR and the [agent roles contract](../../contracts/agent-roles.md).
2. Confirm whether the Lead model route is used on every route or only for
   ambiguous routing and escalation. Core's deterministic state machine remains
   authoritative either way.
3. Confirm whether an explicitly configured fallback route is allowed at all.
   The proposal defaults to `NONE`; any fallback must independently satisfy the
   role capabilities and be visible.
4. Confirm the initial supervisor apply mode. The proposal defaults to
   proposal-only, with `ESCALATE` and `ABORT` always owner-confirmed.
5. Confirm the required reviewer roles and counts per risk/assurance class.
6. Confirm the initial concurrency, backpressure and resource-governor values.
   These are technical/resource bounds, not productivity caps.
7. Decide whether the existing `factory-supervisor` executable should be renamed
   to `factory-integrator` in a later slice to remove the display-name
   collision. This ADR keeps the executable name and disambiguates it in the
   contract.
8. Confirm the initial per-role route/thinking/context policy. The contract
   proposes a starting table; it is persisted, visible and not a hidden default.
