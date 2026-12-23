# Contract: Planner plan-consistency review

**Status:** implemented ADR-0051 W8. **Owner:** Core. **Version:** 1.
**Related:** [ADR-0051](../architecture/decisions/ADR-0051-core-configurable-kernel.md),
[local configuration](local-config.md), [lead conversation](lead-conversation.md),
[autonomy exceptions](autonomy-exceptions.md), [agent roles](agent-roles.md).

## Purpose

The existing `planner` agent role reviews one frozen objective against the
current `PLAN` artifact and the latest `PlanSummary`. This is advisory,
structured evidence: it never grants authority, scope, tools, budgets,
acceptance or a plan decision. **No `PlanCritic` agent or new model role is
added.** Models cannot approve, reject, freeze or widen a plan.

## Request and persistence

- Operator routes on both API routers:
  - `POST /agentic/requests/{id}/plan-consistency-review` (runs one review)
  - `GET /agentic/requests/{id}/plan-consistency-review` (`{review, reviews}`)
- The latest review and history are projected in intake detail, agentic request
  detail and `/agentic/requests/{id}/planning` as `consistencyReview`,
  `consistencyReviews`, `consistencyStatus`, `consistencyVerdict`,
  `consistencyDigest`, `consistencyBlockingCount`,
  `consistencyReviewCurrent` and `consistencyRequiresOwner`.
- Migration `0122_core_w8_reviews_and_evals.sql` adds append-only
  `plan_consistency_reviews` with immutability/delete triggers. Rows bind
  `requestId`, `planRevision`, exact `planSha256`, `objectiveSha256`, optional
  `summaryDigest`, role (`planner`), route revision/provider/model, model call
  reservation/request digest, input digest, sealed content digest and timestamp.
- `plan.consistency_reviewed` events record only ids, digests, counts and route
  identity. No prompt, source body or secret is persisted.

## Route and schema

- Core resolves the current `agent_role_route` for `planner` and validates the
  code-owned role definition, executable/enabled state, capability verification,
  provider connection/credential and effective route. The review uses that exact
  route through the model-call ledger; it never silently substitutes the Lead
  or profile route.
- If the Planner route is unavailable/disabled/unverified, Core records an
  explicit `NOT_TESTED` review with the blocker reason and makes no model call.
  `NOT_TESTED` is visible in Office and never presented as an approval.
- Output is validated by generated JSON Schema (`PlanConsistencyModel`) and
  domain invariants: closed object, `verdict` (`CONSISTENT`,
  `CHANGES_REQUIRED`, `REJECTED`), bounded `summary`, union of bounded
  `findings` (`id`, `severity` `BLOCKING|WARNING`, `category`, `message`,
  `evidenceRefs`). No identity, authority, scope, tool, budget or acceptance
  fields exist.
- Domain validation rejects duplicate ids, oversized/malformed values,
  `CONSISTENT` with blocking findings, and `REJECTED` without a blocking finding.
  Malformed output is persisted as `OUTPUT_INVALID`; a model/transport failure
  is persisted as `MODEL_FAILED`; neither can become an approval.

## Deterministic plan review / freeze effect

- During plan persistence and crash recovery, Core runs/reuses the Planner
  consistency review for the exact current plan/summary snapshot before saving
  `AUTO_APPROVED`. Any blocking, non-consistent, failed or invalid review forces
  the deterministic plan review to `PENDING` and blocks auto-freeze.
- Planning readiness treats a current blocking/failed review on an
  `AUTO_APPROVED` or `PENDING` review as not approved and returns
  `PLAN_CONSISTENCY_REVIEW_REQUIRED` where applicable; `ready`/`startReady` stay
  false.
- Existing Owner authority is preserved: an explicit authenticated
  `OWNER_APPROVED` plan decision still permits execution after the Owner sees
  the findings. Quality Gate, scope, budgets and Charter authority are unchanged.
- A review is current only while it binds the current PLAN revision/hash,
  objective hash and PlanSummary digest. Saving a new PlanSummary or plan makes
  the old review stale (shown as stale in Office); a new review is required.
- An explicit new blocking review on an `AUTO_APPROVED` plan appends a
  `PENDING` owner review; an existing `OWNER_APPROVED` decision is not
  overwritten.

## Office surface

Request workspace shows the latest review status, verdict, plan revision,
Planner provider/model route revision, digest, summary, findings (severity,
category, message, evidence), `Not tested` explanation, failed/stale callouts,
owner-required callout and a real "Run Planner consistency review" action. All
states are EN/ES, accessible and responsive. The button is disabled when no
PLAN artifact exists or Office is offline.

## Acceptance and residual

Covered by domain schema/domain tests, prompt/schema tests, DB immutability
tests, Core HTTP tests (NOT_TESTED route, blocking review blocking auto-approval
and readiness, owner override preserved), Office component/workspace tests and
the real browser fixture journey (Planner route configured via Core capability
probe, deterministic fake model returns a consistent structured review bound to
the saved PlanSummary). A live provider/real-model consistency review is
`NOT_TESTED`; no live inference claim is made.
