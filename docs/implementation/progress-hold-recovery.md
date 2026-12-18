# Progress hold inspection and recovery

**Status:** implemented Core + Office slice; implementer self-tests only, not
independent verification or acceptance. **Date:** 2026-12-18.

**Contract:** `native/src/progress.rs` (deterministic progress supervision) and
the Campaign operational workspace capability (`CAP-050`).

## Problem

A deterministic `DIAGNOSE` or `ESCALATE` decision creates a durable row in
`progress_holds`; while the hold is unresolved, Core refuses to dispatch another
attempt for that work item. The database methods existed and verified
`resolve_progress_hold` could requeue the blocked attempt, but there was no HTTP
route or Office surface for an operator to inspect or resolve the hold. A
Campaign could therefore remain permanently blocked with no supported path out.

## Core API

Both the direct Core router and the `/core-api` Office mount expose:

- `GET /campaigns/{id}/progress` — operator-authenticated read-only projection
  returning:
  ```json
  {
    "campaignId": "<campaign id>",
    "state": null,
    "openHolds": [
      {
        "holdId": "...",
        "campaignId": "...",
        "workItemId": "...",
        "state": "DIAGNOSE",
        "reason": "...",
        "checkpointId": "...",
        "createdAt": "...",
        "resolvedAt": null,
        "resolution": null,
        "resolvedBy": null
      }
    ]
  }
  ```
  `state` is the durable `ProgressSupervisorState` snapshot (camelCase) or
  `null` when no checkpoint has been recorded. `openHolds` contains only
  unresolved holds ordered oldest first. The projection never writes, infers
  progress or grants authority.
- `POST /campaigns/{id}/progress/{work_item_id}/resolve` — operator-authenticated
  mutation with body `{"resolution": "OPERATOR"|"VERIFIED_CHANGE"|"CANCELLED",
  "reason": "..."}`. Core records the authenticated actor (`device:<id>` for a
  browser session, `operator-token` otherwise), requires a non-empty bounded
  reason, requeues the latest blocked attempt for `OPERATOR` and
  `VERIFIED_CHANGE`, and leaves it blocked for `CANCELLED`. Resolving an absent
  or already-resolved hold returns `404`; malformed/empty reasons and unknown
  resolutions return `400`.

Browser-origin mutations remain covered by the existing global device-session
and CSRF middleware; there is no new authority path or model participation.

## Office surface

`CampaignProgressHolds` appears in the Campaign **Overview** tab. It shows:

- the durable tracked-work-item counters (stagnant checkpoints, unsuccessful
  replans and verified advances);
- each open hold with its work item, state, Core reason, timestamp and
  checkpoint reference;
- an explicit resolution selector and required reason field per hold, with
  busy/in-flight protection and typed Core errors shown inline;
- an honest empty state and a non-blocking error when the progress projection is
  unavailable (the rest of the Campaign view still renders);
- an operator-attention signal when one or more holds are open.

The panel is keyed by Campaign id so drafts and errors cannot cross Campaigns.
Copy is translated in English and Spanish.

## Verification and limits

- Core: integration test against both routers and the `/core-api` mount covers
  operator auth, projection, malformed/empty reason rejection, resolution,
  replay `404`, and refresh of open holds; DB tests assert open-hold listing and
  removal after resolution.
- Office: jsdom component tests cover empty/error/reason-required/resolve/retry
  states; a real-Chromium browser component test covers visible controls and no
  horizontal overflow at 1440/834/390/320 px.
- **NOT_TESTED:** independent review, Quality Gate acceptance, real-provider
  Campaign producing a live hold through the full flow, and automated axe/real
  browser acceptance of the whole Campaign page with this panel.
- There is no automatic hold consumer or policy-driven auto-resolution in this
  slice; resolution remains an explicit operator action. Waiting-time telemetry
  (`waitingMs`) is not computed from holds here.
