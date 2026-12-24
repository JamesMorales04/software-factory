# Agentic flow contract

**Status:** proposed for F1-S10. This contract is normative for the typed
agentic-flow records and the deterministic boundaries they must preserve. It
does not claim that every role or provider is implemented.

**Cutover supersession — 2026-12-23:** [ADR-0052](../architecture/decisions/ADR-0052-agent-execution-cutover.md)
and the [agent execution cutover contract](agent-execution-cutover.md) supersede
the "Lead structured output bounds" current bounded-Lead path below, the
migration-era role/route vocabulary and the old `supervisor_policy.enabled`
semantics. Target topology: ten canonical model roles (`lead`, `triage`,
`planner`, `spec_manager`, `explorer`, `librarian`, `implementer`, `repairer`,
`reviewer`, `operation_manager`), routes only from `agents.routes`,
policy-only execution profiles, always-active supervision without
`supervisorPolicy.enabled`, single `reviewer` role with `COMBINED`/`INDEPENDENT`
modes, Planner-declared `reviewPlan` validated against a Core floor,
`semantic_reviewer`/`semanticReviewer` and `reviewer_*` roles removed, and
code-owned prompts/skills/outputs per the
[prompts, skills and outputs contract](agent-prompts-skills-outputs.md). The
bounded Lead sections below are historical; the cutover is implemented in
`rework/agent-execution-cutover` with deterministic package tests and real
Compose/browser/independent acceptance still `NOT_TESTED`/`BLOCKED`.

**Historical implementation note — 2026-11-25:** The "Lead structured output
bounds" section below described the pre-cutover bounded Lead calls. The
[agent roles contract](agent-roles.md) and
[ADR-0049](../architecture/decisions/ADR-0049-per-role-agents-and-operation-supervision.md)
proposed replacing those calls with independent Triage, Planner and Spec Manager
agents; the execution cutover implemented that replacement and retired the
bounded Lead path. The section is retained as historical rationale.

## Authority

Core owns identity, authority, budgets, risk, leases, candidate acceptance and
external effects. A model may propose intent, route, stack, work decomposition,
specifications, knowledge, findings or repairs. A model never grants authority,
selects a tool outside its compiled tool pack, widens scope, changes a frozen
specification, accepts a candidate or approves delivery.

## Request kinds

| Kind | Meaning | Mutation |
|---|---|---|
| `INFORMATIONAL` | Explanation or lookup | None |
| `AUDIT` | Read-only engineering assessment | None |
| `CHANGE` | Repository change | Governed route |
| `REPAIR` | Repair of an exact rejected candidate | Bounded change |

## Routes and assurance

Routes: `NO_AGENT`, `DIRECT`, `DELEGATED`, `FORMAL_SPEC`, `REPAIR`.
Assurance: `NONE`, `STANDARD`, `ELEVATED`, `CRITICAL`.

Route and assurance are separate. Core applies non-weakening floors from
observable facts. A semantic assessment may raise but never lower a floor.

## StackProfile

```text
languages, frameworks, runtimes, package_managers, build_tools, data,
test_frameworks, browser, infra, security_sensitive, conventions,
evidence_refs, confidence, unknowns
```

Deterministic manifests and file inventories are evidence. The model interprets
them. Unknown values remain explicit; they never become invented facts.

## ParticipantPlan

A deterministic compilation of:

```text
route, assurance, risk, work graph, stack, candidate impact, available roles,
specializations, tool packs, accepted skills, budgets, path conflicts
```

Each assignment binds role, specialization, provider/model route, session
identity, tool pack, skill manifests, allowed paths, output contract and budget.
Reviewers are read-only. Implementers and Repairers may write only inside their
lease. The plan cannot be widened by a model.

## Context policy

- Trigger compaction at 70% of the effective context.
- Prefer tool-result clearing and structured notes before compaction.
- At most two consecutive compactions before an audited handoff.
- Handoff at a stable milestone, or sooner if the summary is uncertain.
- Handoff summary carries deterministic identities and artifact references; it
  never replaces durable evidence.
- A new session verifies the handoff with probes before continuing.

## Specs and issue projection

Core owns the frozen spec. A deterministic Spec Publisher may create or update
GitHub issues and a kanban projection. Issue edits/comments are operator context;
they cannot mutate a frozen spec. A material change requires a new spec
revision. A local board is the fallback when GitHub is unavailable.

## Lead structured output bounds

**Historical bounded-Lead note:** the numeric bounds below described the
pre-cutover bounded Lead path. The execution cutover (ADR-0051) replaced that
path with independent per-role Triage, Planner and Spec Manager sessions using
code-owned frozen bundles; the bounded Lead path is retired, not the current
behavior. ADR-0049/ADR-0051 forbid fixed model-request deadlines,
schema/truncation retry counts and output-token product caps; the target uses
verified provider capability, liveness guards that reset on progress and the
deterministic no-progress stop. The rest of this section is retained as
historical rationale.

Historically, Planner, Semantic Triage and Spec Manager were bounded Lead structured calls. A
reasoning model spends `reasoning_content` inside the same `max_tokens`
envelope, so a 4,096-token request can be exhausted before the assistant emits
any JSON; the upstream then returns empty content with `finish_reason=length`.
Core requests 16,384 output tokens for these calls. The frozen provider quote
(up to 100,000 output tokens in the supported profile) and the shared technical
ceilings stay authoritative and may still refuse or settle a call.

Core classifies a measured empty length stop as a typed truncation. It settles
that attempt `UNKNOWN`, keeps its reservation and budget hold, and retries at
most once with double the requested bound, capped at 32,768. The retry has a
new request digest and its own reservation; the first UNKNOWN reservation is
never reused. Transport failures, HTTP errors, refusals, usage-unknown outcomes,
budget exhaustion and every other error are never retried. A second truncation
returns `502 AGENTIC_MODEL_OUTPUT_TRUNCATED` with a bounded diagnostic, and no
WorkGraph, assessment, specification or plan artifact is persisted from
truncated output.

Planner output has a configurable repair loop with no fixed product cap.
After a schema decode failure (`AGENTIC_PLAN_OUTPUT_INVALID`) or a WorkGraph
validation failure (`AGENTIC_PLAN_INVALID`), Core may retry with the same
objective, system prompt and schema; each repair appends one bounded instruction
to the user prompt containing the exact Core error, the repair attempt index
and the reflexive rule: independent units that share a write path must gain a
dependency or become one unit, without changing the objective, allowed paths or
scope. Every repair is a new Lead call with a new request digest and reservation.
The project planning policy `maxPlanRepairAttempts` bounds retries when set;
`null`/absent means no product cap and the evidence-delta no-progress policy is
the loop stop. Core persists no WorkGraph or planning artifact until an attempt
decodes and validates; the successful attempt alone supplies the stored
provider, model, request digest and usage. When the configured bound is reached
Core returns the last bounded `400 AGENTIC_PLAN_INVALID` or
`502 AGENTIC_PLAN_OUTPUT_INVALID` response and creates no Campaign.

Planning/workflow policy is validated project data: `openspecRequired` (default
false) makes OpenSpec mandatory only when set; `requiredArtifacts` and
`requiredReviewers` can add deterministic artifacts/reviewers without weakening
lane floors or Core plan-review authority. `documentationBaseline` is
`none`/preset/custom (no hardcoded AGENTS.md requirement), and Definition of
Done coverage comes from project `QualityPolicy.requiredKinds/requiredTags`
rather than fixed test/functional/negative keys. The Lead proposal budget is
optional (`SpecBudget` timeout/attempt hints are not mandatory), and no fixed
`MAX_WORK_UNITS`, predecessor, graph task or check timeout product caps apply:
only high technical representation/protocol ceilings remain, configurable where
practical.

No-progress detection is evidence-delta based and disableable:
`ProgressPolicy { enabled, identicalFailureThreshold, noDeltaThreshold, action }`.
The breaker triggers on either N consecutive identical failed/blocker evidence
fingerprints or N consecutive checkpoints without a verified evidence delta, then
applies `action` (`DIAGNOSE`, `ESCALATE`, `PAUSE`). Only verified evidence delta
resets stagnation; wall clocks, heartbeats and provider stream activity never do,
so a long progressing build/check is never cut. Thresholds are configured by
the execution profile/runtime defaults and optional autonomy policy remains
explicit; `action` replaces the old fixed observation timeout semantics.

## Role registry and effective route

Core owns a durable role registry (`agent_role_definitions`) and immutable
per-role route revisions (`agent_role_route_revisions`). A role definition
declares its class, structured-output and tool-call requirements, whether it
writes artifacts, whether it is a reviewer or Supervisor, and its allowed tool
packs. Adding a role is a data migration; runtime code must not match on role
names for behaviour.

Every role route records provider, model, base URL, thinking, input/output
bounds, timeout, retries, tool pack, concurrency, fallback policy and an
optional declared fallback. `agent_role_route_heads` selects the effective
revision and the explicit default revision. A reset repoints the head; it never
deletes history. Every read returns `configuredRoute`, `effectiveRoute`,
`defaultRoute`, `source` (`SEEDED_DEFAULT`/`DEFAULT`/`EXPLICIT`), `isDefault`,
`currentUpdatedAt`, `defaultUpdatedAt`, per-field `fieldSources`, resolved model
capabilities with `verificationState`, `executable` and typed blockers. Field
sources distinguish `SEEDED_DEFAULT`, `DEFAULT`, `POLICY_CEILING`,
`MODEL_CAPABILITY` and `ROLE_DEFINITION`. The tool pack and
role authority are code-owned; the Owner route API has no field that can change
them. Effective limits are the strictest of the configured value, the global
policy ceiling and the declared model limit, and the stricter source is named
explicitly. `declaredMaxContextTokens` is the total input+output context budget;
the sum must fit it.

Role definitions are immutable at the database layer. A route is executable
only when its provider connection exists, is enabled, has a stored credential,
advertises the model, and the model's **probe-verified** capability satisfies
the role's structured-output/tool-call requirements. The probe is a bounded
diagnostic action with its own authorization (two calls, token/cost ceilings,
expiry, actor), per-`(provider, model)` single-flight lease, append-only
evidence, recorded usage/cost and monotonic `completed_at` application. An
out-of-order, expired, over-limit or usage-unknown probe remains evidence but
cannot be applied. The applied watermark is the maximum `completed_at` over all
applied probes, including FAILED, so a failed applied probe wins over stale
success flags and an older backlog probe cannot reactivate verification. A
successful evidence reference is substantiated only when the probe's
`completed_at` equals `verification_applied_at`.
Authorization bounds/usage are immutable after consumption, terminal states
cannot regress, and the authenticated actor must match the lease and
authorization; lease release is actor-bound. Declaration, static seeds
or historical evidence are insufficient: `ROLE_CAPABILITY_UNVERIFIED` fails
closed until the bounded Core-owned probe records evidence. Legacy `verified_*`
rows without an applied v2 probe and matching evidence are cleared by migration
and read as `UNVERIFIED`. A failed applied probe clears prior verification. Core never substitutes another route on read or
dispatch. A fallback is used only when the global runtime policy is
`PER_ROLE_DECLARED`, the role declares a distinct available fallback, and the
fallback provider is enabled, credentialed, advertises the model, has a
verified capability and enough token capacity.

Global `agent_runtime_policy` bounds implementer/reviewer concurrency, default
timeout/retries, the handoff TTL and the fallback mode; evidence-delta
no-progress thresholds/actions come from the frozen progress policy above. These are liveness/transport values, not productivity stops; the
deterministic no-progress breaker remains the hard stop. No model/tool stall
guard is implemented in S1; later runtime work must use streaming/heartbeat
liveness, process/transport liveness and explicit cancellation, never a total
deadline on a progressing non-streaming call. `supervisor_policy` (pre-cutover name) configured triggers, intervention bound,
mode, cooldown and owner escalation; **the implemented cutover changes this**:
supervision is always active with no `enabled` field, the role is
`operation_manager` (mandatory with `lead`), and the process
`factory-supervisor` is unrelated. The operation_manager only diagnoses and
proposes. Under `PROPOSAL_ONLY`, only the Owner decides; the Lead never applies
a proposal. A bounded-pause mode lets Core apply a pause only.

Handoff replay is validated as: schema first, then
`(campaign_id, idempotency_key)` and canonical digest, then expiry/lease/state.
A matching receipt whose campaign, idempotency key and digest match returns
`replayed=true`; a different digest or a crossed receipt is a conflict. `risk`
and `assurance` are Core echoes. A REPLAN is Core-started as a Planner handoff;
Core never authors a WorkGraph and no plan is accepted without a Planner
receipt.

The S1 Core surface is specified in
[agent-per-role Core foundation](../implementation/agent-roles-s1.md). Agent
sessions, handoffs, the Lead state machine and the Supervisor runtime are not
implemented by that slice.

## Repair

A RepairPacket binds the exact rejected candidate, findings, failed checks,
allowed paths, risk and remaining budget. The Repairer returns a ChangeSet from
that candidate. Core creates C+1, invalidates C evidence and revalidates. R0 may
be autonomous under policy; R1 is bounded; R2/R3 and reserved effects follow the
owner charter.

## Owner charter

A durable owner charter defines domains, projects, risk appetite, budgets,
reserved matters, expiry and revocation. Execution, repair, delivery and policy
autonomy are separate. Credentials, isolation, production, destructive
migrations, public contracts, security exceptions, policy changes, out-of-budget
work and cross-project effects are reserved unless specifically delegated.

## Observability

Core records each participant's role, specialization, provider/model, session,
context/handoff, tools, skills, usage, latency, cost and decision reasons. No
private reasoning or secret is exposed. Telemetry never grants authority.
