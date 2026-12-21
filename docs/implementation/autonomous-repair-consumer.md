# Autonomous Gate repair consumer

**Status:** implemented Core slice; implementer self-tests only, not
independent verification or acceptance. **Date:** 2026-12-21.

**Contract:** bounded repair orchestration (`CAP-064`) and provider-agnostic
bounded autonomy (`CAP-055`).

## Problem

The deterministic Gate records `autonomy_repairs = AUTHORIZED` when the frozen
execution profile allows a bounded R0/R1 repair, but there was no consumer that
turned that decision into a repair request. Repairs required an operator to
press the confirmed `POST /campaigns/{id}/repair` action every time, so the
recorded autonomy policy had no effect.

## Implementation

- **DB query:** `Database::authorized_repairs_awaiting_request(limit)` returns
  `AUTHORIZED` `QUALITY_GATE` repair decisions whose candidate has no linked
  `repair_requests` row, oldest first, bounded to 1–64 rows.
- **Core startup consumer:** `run_authorized_repair_consumer` runs alongside the
  accepted-repair promoter, polling every 5 seconds. For each pending decision
  it:
  1. requires `decision = AUTHORIZED`, `repair_trigger = QUALITY_GATE` and
     risk class R0 or R1;
  2. requires the decision candidate to still be the Campaign's latest
     candidate;
  3. calls the same preparation path as the manual repair endpoint, which
     revalidates the decided `REPAIR_REQUIRED` Gate, V2 subscription profile,
     Project configuration and any active owner charter / reserved matter;
  4. creates the linked autonomous repair intake request with principal
     `core:autonomy-repair`, advances the Project repair base exactly as the
     manual path does, and enqueues the autopilot;
  5. records an idempotent `autonomy.repair_enqueued` event on the Campaign.
- **Failure handling:** a refused or failed preparation records one
  `autonomy.repair_not_enqueued` event with the Core status and is skipped for
  the rest of the process lifetime; it is re-attempted only after restart.
  Unresolved decisions are never retried in a tight loop.
- **Manual endpoint:** `POST /campaigns/{id}/repair` keeps its auth and explicit
  `confirm: true` requirement and now shares the same preparation function,
  preserving its response shape.

No schema migration was added: `autonomy_repairs` and `repair_requests` already
provide the immutable decision and the per-candidate idempotency link.

## Verification and limits

- Core integration test seeds an authorized R0 decision for a latest candidate
  with a `REPAIR_REQUIRED` Gate and verifies: pending query returns the row;
  automatic preparation creates exactly one linked autonomous intake request
  with the candidate commit, finding and cycle context; and the pending query is
  empty afterwards.
- A process-level E2E test restarts the real Core binary with an `AUTHORIZED`
  decision and a refused decision, and asserts the startup consumer creates one
  linked request, records the registered audit events, and does not duplicate
  after another poll; see
  [Phase 3 slice verification](phase3-slice-verification.md). That test also
  caught and closed the missing `EVENT_KINDS` registration for
  `autonomy.repair_enqueued` and `autonomy.repair_not_enqueued`.
- **NOT_TESTED:** live provider repair execution to an accepted candidate,
  independent review and Quality Gate acceptance. The consumer does not reuse
  the original Campaign/work item; it creates a linked autonomous request from
  the rejected candidate, matching the existing manual repair semantics. It does
  not bypass the charter, profile, risk, points or cycle policy.
