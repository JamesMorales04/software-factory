# Phase 3 slice verification (PRs #108–#110)

**Status:** implementer deterministic verification and one production defect fix;
not independent acceptance or live-provider acceptance. **Date:** 2026-12-21.

This slice closes the verification gaps identified after merging:

- PR #108 (scheduler priority/FIFO, frozen check timeout, heartbeat retry,
  lease timestamps in milliseconds)
- PR #109 (`progress_hold` projection and explicit operator recovery)
- PR #110 (Core startup consumer for `AUTHORIZED` bounded autonomy repairs)

## Defect found and fixed

The process-level startup test proved that the #110 consumer never recorded
its audit events: `autonomy.repair_enqueued` and
`autonomy.repair_not_enqueued` were missing from `Database`'s registered
`EVENT_KINDS` allowlist, so `record_event_once` returned
`Invalid("unknown event kind")` and the consumer discarded the error. Both
kinds are now registered and the consumer logs a warning instead of silently
discarding an audit-event failure.

## Added deterministic verification

- **Core startup auto-repair E2E**
  (`native/tests/e2e_fixture_dispatch.rs`,
  `core_startup_consumer_enqueues_authorized_repair_once_and_records_refusal`):
  starts the real `factory-core` binary and fixture provider configuration,
  registers a Project, seeds an autonomous V2 profile/policy plus an
  `AUTHORIZED` `QUALITY_GATE` decision for a latest candidate with a
  `REPAIR_REQUIRED` Gate, and restarts Core. Asserts:
  - the startup consumer creates exactly one linked autonomous repair request
    from the candidate commit and cycle context;
  - `autonomy.repair_enqueued` is recorded once with the exact repair/request
    identity and `replayed=false`;
  - a second `AUTHORIZED` decision whose Gate is `ACCEPTED` is refused without
    a request and records one `autonomy.repair_not_enqueued` event with
    `status=409`;
  - after another full poll interval there are still exactly one linked
    request and two audit events (no duplicate enqueue or retry loop).
- **Office full Campaign page in real Chromium**
  (`office/src/views/CampaignDetail.browser.test.tsx`): renders the whole
  Campaign Detail route with a deterministic progress hold; asserts the
  progress-hold heading/counters are visible at 1440/834/390/320 px with no
  page overflow, a resolve attempt without a reason is rejected client-side,
  and selecting `OPERATOR` with a reason calls the Core resolve API once.

## Existing coverage confirmed

- `cargo test ... core_startup_consumer_...` (new) and the existing scheduler
  priority/FIFO unit tests, frozen 600-second check timeout bounds, heartbeat
  failure policy (retry transient/lease errors, stop on 401/403), and live
  Core heartbeat HTTP lease checks in `e2e_dispatch_negative`.
- Existing Core integration test for `GET /campaigns/{id}/progress` and
  `POST /campaigns/{id}/progress/{work_item_id}/resolve`, plus the Core
  `authorized_autonomy_repair_creates_a_linked_autonomous_request_once` test.

## NOT_TESTED

- No live paid provider was configured in this environment, so the complete
  provider-backed cycle (`REPAIR_REQUIRED` → autonomous repair → real model
  candidate → new Gate) and real `progress_hold` generation through a live
  campaign remain **NOT_TESTED**.
- Independent review, Quality Gate acceptance, restart timing under a real
  deployment, and manual screen-reader/keyboard acceptance remain pending.
