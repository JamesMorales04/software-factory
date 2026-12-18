# Campaign agent-runtime Office evidence — 2026-11-26

**Tested candidate:** `2c677d2967f15d97b1c16f9cbec713cb0fdc9ed5`  
**Tested tree:** `3059fa9786145644dc31acf47e318f4a4be17d89`  
**Route:** `/campaigns/c1?tab=agentRuntime`  
**Result:** implementer self-test `PASS` against a stateful `/core-api` fixture.
This is not independent acceptance, a real Core campaign, a real preparation or
provider run, or a Quality Gate decision.

| Check | Result | Evidence |
|---|---|---|
| role-sessions | PASS | role, session, identity, route, revisions and read-only tool packs are visible |
| frozen-facts | PASS | risk, assurance, paths, policy revisions and revision maps are visible |
| policy-sources | PASS | every scheduler limit shows its value and per-field source |
| usage-unmeasured | PASS | measured usage and UNMEASURED calls are separated without estimation |
| prepare-confirmation | PASS | Prepare requires confirmation, explains cost/effect and moves focus to the confirm control |
| prepare-success | PASS | prepare invokes the authenticated Core endpoint with CSRF and refreshes the typed stage/handoff projection |
| handoff-detail | PASS | a handoff opens with envelope inputs, constraints, evidence, context and receipts |
| handoff-replay | PASS | replay returns the prior durable receipt without a state transition |
| handoff-cancel | PASS | cancel requires a reason, invokes Core and refreshes the terminal ledger state |
| owner-decision | PASS | owner-only decision requires a reason, invokes Core and renders APPLIED without another control |
| offline-recovery | PASS | a failed refresh keeps the last projection and exposes a stale/retry state |
| responsive-axe | PASS | no horizontal overflow and no serious/critical axe findings at 1440, 834, 390 and 320 px |
| i18n-es | PASS | the complete runtime surface renders in Spanish |
| console-network | PASS | no unexpected console, page or HTTP failure |

## Honest limits

- Core was not started; the fixture reproduces the S2b DTO shapes and status codes.
- `POST /campaigns/{id}/agent-runtime/prepare` was not exercised against real Core.
- No provider, model, credential or paid inference was used.
- No real Campaign was created or prepared.
- Independent verification and the Quality Gate remain `NOT_TESTED`.
