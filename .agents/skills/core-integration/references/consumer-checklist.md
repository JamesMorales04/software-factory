# Core consumer checklist

Use the rows relevant to the surface; every consumer must prove its authority
and negative paths.

## Universal

- [ ] Consumer uses an existing typed Core contract/API or the Core owner added
      the missing contract; no direct DB/file/state writes.
- [ ] No policy reimplementation in client/Worker/adapter/script; scope, risk,
      budgets, routes, tools, environment and Gate decisions come from Core.
- [ ] Identity follows the accepted local/service/Tailscale contract; no second
      auth path or trusted unverified header.
- [ ] Lease/generation/attempt/workspace capability/operation grant/idempotency
      key/expected revision/hash/approval digest carried exactly where required.
- [ ] Unknown fields/versions rejected; typed errors/status/codes handled; no
      prose parsing or silent old-shape acceptance.
- [ ] Mutations idempotent; stale/conflict refreshed; no blind retry of paid,
      dispatch, claim or external-effect outcomes.
- [ ] Projections show loading/empty/error/offline/conflict/stale/recovery
      truthfully; `null` optional budgets visible as unlimited; no fabricated
      state or hidden caps.
- [ ] New durable settings added to accepted config contract; no parallel client
      source of truth.
- [ ] Secrets/prompts/source bodies never in logs/events/URLs/Git/telemetry.
- [ ] Out-of-ownership/shared files untouched; required contract/parity/docs
      updates handed off with exact paths.

## Office / browser

- [ ] Every control calls a real Core operation through the typed client.
- [ ] Loading/empty/error/offline/conflict/recovery states exist and are tested.
- [ ] Accessibility, responsive layout, localization parity and visual review
      for the changed surface; parity/capability/tracker updates requested.
- [ ] No enrollment/login/identity-header shortcut outside accepted access ADR.
- [ ] Test fixtures mirror exact Core wire shapes; real browser/fixture Core
      journey run for user-visible behavior.

## Worker / Supervisor

- [ ] Assignment claim/report/lease/generation exact; stale lease rejected.
- [ ] Workspace operations carry valid Core operation grant + capability;
      named volume only; no host FS/host mount/socket/credential fallback.
- [ ] Provider/turn accounting and tool gateway/registry paths exact; tool
      events/context events redacted and bounded.
- [ ] Candidate/evidence deterministic; cleanup/reconciliation confirmed;
      `UNKNOWN`/failed outcomes not retried blindly.

## Verifier / Reviewer

- [ ] Role identity and exact candidate/action/commit/tree/spec/environment
      binding validated.
- [ ] Checks run in the accepted environment revision; stale checks re-run;
      receipt includes exact identity/result and `oracleDigest` where required.
- [ ] Semantic review always on per accepted policy; findings validated by Core;
      never edit tests/spec/candidate to force pass.

## Provider / model gateway / tools

- [ ] Provider route/connection from registry/config; adapter capability
      validated; no provider/model literal policy branches.
- [ ] Credentials stay in trusted provider plane; no sandbox/client/log leak.
- [ ] Model output strict-decoded/validated; no authority/scope/tool/budget
      grant from model text.
- [ ] Tool/MCP calls go through Core gateway/catalog/pack/grant; no raw server
      connection or arbitrary shell from UI/client.

## CLI / automation / tests

- [ ] Uses same public/authenticated Core API as product; test-support routes
      never used by production paths.
- [ ] Config export/import/validate atomic; work-state rows excluded; secrets
      ignored/not logged.
- [ ] Repeatable tests include wrong auth, stale revision/lease, duplicate
      idempotency, unknown outcome, missing prerequisites and cleanup.
- [ ] Real Core/API/browser/process evidence recorded; anything unexercised is
      `NOT_TESTED`/`BLOCKED`.
