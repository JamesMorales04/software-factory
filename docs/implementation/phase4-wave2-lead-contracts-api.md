# Phase 4 Wave 2 — Lead autonomy and conversation API (partial)

**Status:** Core API slice; UI, provider-agnostic autonomy and mode removal
remain pending. **Date:** 2026-12-22.

- New operator-authenticated routes on both API routers:
  - `GET/POST /projects/{id}/autonomy-charter`: default/persisted versioned
    `AutonomyCharter` with camelCase projection, budgets, exclusions, external
    effects and reserved actions; active revision increments.
  - `GET/POST /agentic/requests/{id}/plan-summary`: durable `PlanSummary`
    resolved by intake or lead request id, with derived defaults from objective,
    planning artifacts and active charter; digest persisted.
  - `GET/POST /agentic/requests/{id}/questions` and
    `POST /agentic/requests/{id}/questions/{question_id}/answer`: bounded
    `LeadQuestion` lifecycle (`ASKED`/answered), request-ownership checks.
- Core integration test covers both routers, unauthenticated denials, charter
  revision activation, plan-summary defaults/update/validation and question
  answer flow.
- **Pending for Wave 2 completion:** Office chat/Plan Summary/Go-Edit UX,
  automatic plan→policy grant derivation, removing `REVIEW_PLAN` from user
  paths, provider-agnostic route validation replacing opencode-go-specific checks,
  and exception gating for irreversible/budget effects. Wave 3 (context/handoff,
  always-on semantic review, oracle enforcement) and Wave 4 (Windows + full
  browser autonomous E2E) remain pending.
