# Delivery attempt CAS, fencing and terminal-state guard

**Status:** Core DB/transition slice; implementer self-tests only, not
independent verification or acceptance. **Date:** 2026-12-21.

**Contract:** risk-tiered delivery (`CAP-026`,
`docs/contracts/delivery-policy.md`), audit finding DP-04.

## Problem

`update_delivery_attempt` was an unconditional `UPDATE ... WHERE attempt_id=?`
with `COALESCE` fields. A stale or concurrent writer that had read an older
attempt could overwrite a newer state, including downgrading `MERGED` to
`BLOCKED` or replacing the recorded merge commit. State changes, audit events
and incidents were separate writes, so a crash between them could leave state
without its event.

## Implementation

- Migration `migrations/0111_delivery_attempt_cas.sql` adds
  `state_version INTEGER NOT NULL DEFAULT 0` to `delivery_attempts` and a
  `BEFORE UPDATE OF state` trigger that prevents leaving terminal `REVERTED`
  and prevents downgrading `MERGED` to anything other than `MERGED`,
  `NEEDS_ATTENTION` (incident) or `REVERTED` (manual revert).
- `DeliveryAttemptRecord` exposes `stateVersion` (serde default for legacy
  callers) and every attempt SELECT includes the version.
- `Database::update_delivery_attempt` and `claim_delivery_attempt` increment
  `state_version`; `claim_delivery_attempt` remains an atomic conditional
  `PENDING|AUTHORIZED|BLOCKED -> MERGING` claim.
- New `Database::transition_delivery_attempt(attempt_id, expected_version,
  update, events)` performs a single-transaction compare-and-swap
  (`WHERE attempt_id=? AND state_version=?`), appends the supplied audit events
  in that same transaction, and returns `Conflict("delivery attempt version
  conflict")` without writing an event when the version is stale.
- `DeliveryService` uses the CAS transition with the current version for:
  restart merge reconciliation, authorization+`MERGING`, final `MERGED`,
  `BLOCKED` failure, and incident `NEEDS_ATTENTION`/`INCIDENT_OPENED`. Manual
  revert also increments the version inside its existing transaction.
- `update_delivery_attempt` remains for non-security fields used by existing
  callers, but its terminal-state downgrade protection is enforced by the
  database trigger.

## Verification and limits

- New deterministic test
  `delivery_attempt_transitions_are_cas_fenced_and_terminal_state_cannot_downgrade`
  asserts a stale version cannot write state or a false event, a valid CAS to
  `MERGED` appends exactly one `MERGED` event and bumps the version, and a
  subsequent unconditional downgrade is rejected while the stored commit and
  version remain intact. The full deterministic delivery suite (34 tests)
  passes.
- **NOT_TESTED / pending:** automatic delivery triggered from Gate acceptance,
  durable background post-merge polling (the existing 200 ms loop still runs
  inside the HTTP request), real GitHub concurrency/permissions/protection,
  multi-process Core contention and crash injection between DB and GitHub
  calls remain open. No Office UI changed.
