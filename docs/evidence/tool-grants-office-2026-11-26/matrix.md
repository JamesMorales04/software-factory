# Tool grants Office evidence — 2026-11-26

**Tested candidate:** `90608abfa89df50034de6e1c5017b14736a643ae`  
**Tested tree:** `83163efc81221e2fe2b8578d52cae6b96269462d`  
**Routes:** `/tool-grants`, `/campaigns/c1?tab=agentRuntime`  
**Result:** PASS against a stateful `/core-api` fixture.
This is not independent acceptance, a real Core policy/catalog/grant, a real Campaign or provider run, or a Quality Gate decision.

| Check | Result | Evidence |
|---|---|---|
| policy-load | PASS | the deployment policy loads with revision, source manifest and all fields |
| policy-classes | PASS | all nine capability classes and both owner-only marks are visible |
| policy-validation | PASS | an invalid numeric field renders inline and never calls Core |
| policy-save | PASS | save sends the exact revision with CSRF and renders the new revision |
| policy-class-edit | PASS | class disposition is explicit and the owner-only warning is shown |
| policy-reset | PASS | reset requires a reason and a confirmation, then writes a new revision |
| catalog-register | PASS | registration creates an untrusted source and states the consequence |
| catalog-trust | PASS | catalog trust is a one-way Owner decision with a required reason |
| catalog-policy-revoke | PASS | a source is removed from the effective policy without claiming catalog untrust |
| grants-filter | PASS | Campaign and state filters are sent to Core and only matching grants remain |
| grant-revoke | PASS | revoke requires a reason and moves the exact grant to REVOKED |
| owner-approve | PASS | approval requires a reason and states the delivery/PR/merge boundary |
| owner-403 | PASS | a CSRF/origin denial is shown as a typed 403 without changing the request |
| policy-409 | PASS | a stale policy revision shows the stale state and a reload action |
| responsive-axe | PASS | no horizontal overflow and no serious/critical axe findings at 1440, 834, 390 and 320 px |
| i18n-es | PASS | the complete tool-grant surface renders in Spanish |
| responsive-es-320 | PASS | the Spanish surface has no horizontal overflow and no serious/critical axe findings at 320px |
| campaign-integration | PASS | the Campaign runtime tab shows Campaign-scoped grants, REPLAN_REQUIRED/ESCALATED, and owner approvals without inventing a replan handoff id on the current S2d base |
| offline | PASS | an offline event keeps the projection visible and announces the state |
| console-network | PASS | no unexpected console, page, 404 or 5xx failure — {"consoleErrors":[],"pageErrors":[],"httpFailures":[],"httpNotFound":["http://127.0.0.1:5201/core-api/campaigns/c1/telemetry","http://127.0.0.1:5201/core-api/campaigns/c1/telemetry"]} |

## Honest limits

- Core was not started; the fixture reproduces the S2d DTO shapes, status codes and CSRF/403/409 paths.
- No real Campaign, policy revision, catalog source, grant or Owner decision exists.
- No provider, model, credential or paid inference was used.
- Independent verification and the Quality Gate remain `NOT_TESTED`.
