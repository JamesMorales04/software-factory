# Tool grants Office evidence — 2026-11-26

**Status:** implementer self-test evidence against a deterministic
`/core-api` fixture. This is not independent verification, real Core evidence,
real Campaign evidence or a Quality Gate decision.

The exact candidate SHA/tree, checks, screenshots, axe results and honest limits
are recorded in:

- [manifest.json](tool-grants-office-2026-11-26/manifest.json)
- [matrix.md](tool-grants-office-2026-11-26/matrix.md)
- [run.log](tool-grants-office-2026-11-26/run.log)

## What the fixture journey covers

- `/tool-grants`: policy load, all nine class dispositions, locked Owner-only
  NETWORK/SECRETS/EXECUTE_ARBITRARY marks, inline numeric/audit validation,
  save with the exact revision and CSRF, a permitted class edit, reset
  confirmation, stale-revision 409 and reload, catalog registration/trust/
  one-way explanation, policy trust removal, grant filters, ACTIVE-only revoke
  with reason, pending Owner request approval/denial, a 403 CSRF/origin denial,
  an approval with a returned grant, an approval with a null grant that is
  never rendered as issued, offline notice, EN/ES and `1440/834/390/320`
  layouts with axe, including Spanish at 320px.
- `/campaigns/c1?tab=agentRuntime`: Campaign-scoped grants, acquisition
  requests including `REPLAN_REQUIRED`/`ESCALATED` without an invented replan
  handoff id, and Campaign Owner approvals.

## Honest limits

- Core was not started. The fixture reproduces S2d DTO shapes, status codes,
  CSRF enforcement and 403/409 paths; it is not real Core.
- No real policy revision, catalog source, grant, Owner decision, Campaign,
  Worker/gateway validation, provider call, credential or paid inference ran.
- No independent verifier, reviewer, acceptance oracle or Quality Gate ran on
  this candidate.
- The slice is rebased on S2d `df2e0db1`, but the S2d worktree still had
  uncommitted follow-up validation at review time. The exact server-side
  owner-only rejection remains to be rechecked after that commit.
