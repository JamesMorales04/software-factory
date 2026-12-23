# Contract: Lead conversation context and PlanSummary questions

**Status:** implemented ADR-0051 W8 (extends the W1/W2 intake conversation and
PlanSummary routes). **Owner:** Core. **Version:** 1.
**Related:** [intake follow-up](intake-follow-up.md),
[plan consistency review](plan-consistency-review.md),
[agent roles](agent-roles.md).

## Durable records

- `intake_messages` is append-only per request (operator messages, idempotency
  key, body SHA-256, durable insertion order). Message creation on a terminal
  request still starts exactly one follow-up child per the
  [intake follow-up contract](intake-follow-up.md).
- `lead_plan_summaries` stores immutable revisions of `PlanSummary` (objective
  `what`, `changes`, `tools_to_install`, verification/risk/budget summaries,
  external effects, questions, canonical digest).
- `lead_questions` stores durable Lead questions (`ASKED`/`ANSWERED`/
  `CANCELLED`, bounded prompt/options/answer). Saving a PlanSummary with new
  questions persists those questions into `lead_questions`; an existing durable
  question (including a later answer) is never overwritten by an older summary
  snapshot.

## Conversation context for assessment/planning

Core builds one bounded, redacted projection
(`native/src/lead_chat.rs`):

- latest up to 20 operator messages (body max 2,000 chars each; total context
  8,000 chars), oldest-to-newest among kept messages; omitted counts are
  explicit;
- latest up to 20 answered Lead questions (prompt/answer bounded);
- latest PlanSummary digest and bounded fields (what/changes/tools/verification/
  risk/external effects/budget);
- canonical `context_sha256` over the projection.

Each field is bounded, control characters removed, and redacted through the
process secret registry plus bearer/keyed-secret redaction before it reaches a
model prompt or any projection. Messages are untrusted data in prompts: they
can clarify objective constraints but cannot change schemas, grant tools/
authority, widen scope/risk, approve work or override Core policy.

The projection is included in Lead assessment (`AssessmentRequest.conversation`)
and Planner planning prompts (and therefore the consistency review input
digest). Current-request conversation is used; follow-up lineage is exposed as
`parentRequestId`/`sourceMessageId` and the child objective is the source
message body, without inheriting frozen parent evidence.

## Projections and Office

- Intake summary/detail returns `messages` in durable order with
  `followUpRequestId`; every request summary exposes `parentRequestId` and
  `sourceMessageId` so the follow-up parent/child link renders in both
  directions.
- Request workspace displays the durable conversation, follow-up composer/state,
  PlanSummary, answerable Lead questions (including PlanSummary questions),
  Planner consistency review and request-bound autonomy exceptions.
- Operators can prepare a PlanSummary from the current proposal/plan, answer
  questions, send pre-freeze context or start a follow-up from a terminal
  request. The UI never fabricates a Lead reply; status text is derived from
  Core state.
- The real Chromium fixture journey prepares a PlanSummary and runs the Planner
  consistency review from the request UI, then creates a follow-up from the
  completed parent conversation UI; the child objective/lineage are verified via
  Core. PlanSummary question persistence and answering are covered by Core API
  tests and Office component tests.

## Residual

Live provider inference with conversation context is `NOT_TESTED`; fixture
model tests and browser journey cover the deterministic path. Conversation
redaction is best effort plus the process secret registry; operators should not
paste real secrets into messages (Core never renders them in audit/events and
redacts registered/keyed patterns before prompts).
