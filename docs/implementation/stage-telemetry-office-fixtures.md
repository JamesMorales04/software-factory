# Stage telemetry — deterministic fixture plan

**Status:** fixture requirements for the future UI slice. No fixture code is
committed here; no browser/stack run was performed.
**Base:** `12f420936224c3553745020e9d6385007b499d98`.
**Parent:** [stage-telemetry-office-plan.md](stage-telemetry-office-plan.md).

These fixtures exist to exercise every matrix state with a **frozen contract**.
They are development and verification inputs, never product acceptance. A fixture
must not contain prompts, completions, source bodies, credentials or real
personal data. IDs and hashes are synthetic but shape-valid.

## 1. Fixture cases

| ID | Campaign shape | Contract state | UI assertions | Evidence level |
|---|---|---|---|---|
| F-01 | Complete run, three stages (plan, execute, verify), all timings recorded, one candidate, Gate pending | `coverage=COMPLETE`, `usage.coverage=KNOWN` | Stage order and labels; start/finish localized; duration equals recorded delta; no `ACCEPTED`; candidate/evidence refs only | fixture |
| F-02 | Campaign exists, no durable run/stage | `run=null`, `stages=[]`, `coverage=UNKNOWN`, reason `NO_DURABLE_RUN` | Empty state explains telemetry starts after a run; no invented rows; link to Plan/pulse | fixture |
| F-03 | Run exists, one stage has `finishedAt=null` | `coverage=PARTIAL`, reason `MISSING_TIMING`, `observedDurationMs=null` | `Unknown` for finish/duration; never `0 ms`; `PARTIAL` badge visible | fixture |
| F-04 | Failed stage with typed error, attempt 2, recovery ref | `error={code,class,retryable:true,...}`, `attempt=2` | Error code/class/retryable; attempt ordinal; recovery ref as fact; no retry button | fixture |
| F-05 | Two model calls measured, one `usage_known=false` | `usage.coverage=PARTIAL`, `calls=3`, `measuredCalls=2` | Measured subtotal plus `PARTIAL`; unknown call not counted as zero; no fake total cost | fixture |
| F-06 | Events page truncated / replay rejected | `coverage=PARTIAL`, `EVENTS_TRUNCATED` or `REPLAY_REJECTED` | Attention callout with reason and Events link; no green summary; bounded list | fixture |
| F-07 | First load succeeds, second load fails | data present + refresh error | Last data stays; `STALE`/offline callout; retry; `aria-live`; no frozen "live" label | fixture (browser) |
| F-08 | Session expired / 401 | API error | Safe recovery message; no partial data leak; no retry storm | fixture (browser) |
| F-09 | Invalid `?stage=` / `?run=` / `?attempt=` | data valid, ids unknown | Falls back to full list with a truthful note; URL remains stable; no crash | fixture (browser) |
| F-10 | Run/attempt filter selected | two runs, one attempt each | Only matching stages shown; back/forward/reload restores; counts remain truthful | fixture (browser) |
| F-11 | No model-call attribution available | `coverage=UNKNOWN`, reason `UNATTRIBUTED_MODEL_CALLS` | Explicit "not attributed" state; no global ledger numbers shown as Campaign usage | fixture |
| F-12 | Campaign with `inference`/spend excluded from contract | field absent | No spend row or placeholder; no "0 cost" | fixture |

## 2. Fixture construction rules

1. Derive fixtures from the frozen contract types, not from hand-written
   untyped objects that can drift.
2. One fixture per state; do not combine `PARTIAL` and `FAILED` unless the
   matrix row explicitly tests the combination.
3. Every nullable timing/usage has a paired `coverageReason`; a `null` without a
   reason is a fixture defect.
4. Hashes are 64 lowercase hex; ids are shape-valid (UUID or documented prefix).
5. Redaction: fixture payloads contain only allowlisted keys; assert the UI
   renders `[REDACTED]` rather than unknown secret-shaped values.
6. Language: run each visual fixture in EN and ES; no hardcoded English.
7. Widths: 1440, 834, 390 for F-01/F-04/F-05; at least 390 for the rest.
8. A fixture screenshot is labelled fixture; it is not acceptance.

## 3. Negative assertions (must fail the slice if violated)

- No `ACCEPTED` label unless the Gate fixture records it for the exact
  candidate.
- No `0` or `0 ms` for an unknown timing/usage.
- No "retrying…" animation without a recorded retry/recovery.
- No prompt, completion, source, credential or raw `event.detail` visible.
- No global model-call table rendered as Campaign usage.
- No success/complete coverage badge when a truncation/replay alert exists.

## 4. Evidence plan

- Component tests consume the fixtures directly.
- The real Compose browser journey uses Core-recorded deterministic data, not
  these fixture objects; the matrix rows remain `NOT_TESTED` until that run is
  executed and bound to an exact candidate.
- Each future evidence manifest lists fixture ID, matrix ID, screenshot name,
  console/network result, and limitation.
