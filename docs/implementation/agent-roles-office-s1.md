# Agent-role Office configuration (S1 Office slice)

**Status:** implemented Office configuration surface and implementer self-test.
No runtime agent session, handoff ledger, reviewer-fleet execution, Supervisor
runtime or live provider verification is delivered by this slice.

**Base candidate:** `33b814008049ed8834ec97019b5a95547293f136`.
**Tested source candidate:** `014defb68e9961bdaed5ff5b6658206119ac65f3` (tree `1a109cd504b0a10c47e8a8b6af097aca4b01097d`).
**Branch:** `factory/agent-roles-office-20261125`.
**Supersedes nothing:** the Core foundation stays described by
[agent-roles-s1.md](agent-roles-s1.md); this document only covers the Office
surface added on top of it.

## Surface

`Settings → Agents` (`/settings?tab=agents`) renders one coherent operator
surface backed only by the Core role/policy API and the generated
`office/src/generated/agentRoles.ts` DTOs:

- role matrix for all 16 canonical roles: enabled/default state, executable and
  blockers, provider/model/thinking, effective token bounds, timeout, retries,
  effective concurrency and ceiling source, fallback, read-only tool pack,
  capability verification state and last probe;
- selected-role editor with every writable route field, per-field
  `fieldSources`, effective value, revision, default route values (including
  `baseUrl`) and revision/time, code-owned definition facts, confirmation before
  disable, reset or role switch, first-invalid-field focus, and audit;
- capability panel with declared/verified facts, verification source/evidence
  and a bounded probe action. It states that the saved route is probed (not an
  unsaved draft), explains why the action is disabled, keeps probe results per
  role, prevents a second concurrent probe and drops a result when the saved
  provider/model or capability evidence changes. The probe result shows status, applied flag,
  authorization calls/token bounds/cost, measured tokens/cost and
  `usageKnown`; no credential is rendered or stored by Office;
- runtime-policy editor with all seven fields, revision/source and default
  values;
- Supervisor-policy editor with enabled, all five triggers, intervention bound,
  intervention mode, cooldown, owner escalation, executable-route check,
  confirmation before enable and default values, plus an explicit link to the
  Supervisor role route editor;
- role, runtime-policy and Supervisor-policy audit entries;
- loading/refresh, empty, initial error, stale-snapshot/offline-retry, typed
  4xx/CSRF, stale-revision reload, inline validation, per-role feedback/dirty
  isolation, unsaved-edit confirmation (role switch, refresh or slow reload),
  one-in-flight refresh and success states;
- English/Spanish catalogs and desktop/tablet/narrow layouts.

Role definitions, authority and tool packs stay read-only because they are
code-owned. Office can edit the effective route/policy and reset to the default
revision. Editing the default revision itself is not exposed by this slice.

## Validation

Client validation mirrors the visible Core constraints: numeric ranges
(input `1..10,000,000`, output `1..1,000,000`, timeout `1..3600`, retries
`0..10`, role concurrency `1..32`, runtime concurrency `1..32`, handoff TTL
`1..86,400`, no-progress `1..100`, Supervisor thresholds `1..100`,
interventions `0..100`, cooldown `0..86,400`), enabled provider/model,
declared capability for the exact provider/model, HTTPS-or-loopback base URL
without credentials/query/fragment, declared fallback required and different
from the primary route, verified capability before dispatch, and Supervisor
route executability before enabling. Core remains the authority; a client error
never replaces a Core response.

## Components

| File | Responsibility |
|---|---|
| `office/src/views/AgentRoles.tsx` | load, selection, mutations, probe, audit, stale/retry state |
| `office/src/components/agent-roles/AgentRoleMatrix.tsx` | responsive role matrix |
| `office/src/components/agent-roles/AgentRoleEditor.tsx` | route editor, definition, confirmations, audit |
| `office/src/components/agent-roles/AgentPolicyEditors.tsx` | runtime and Supervisor policy editors |
| `office/src/components/agent-roles/CapabilityProbePanel.tsx` | declared/verified capability and probe result |
| `office/src/components/agent-roles/agentRoleDraft.ts` | route draft and validation |
| `office/src/components/agent-roles/agentPolicyDraft.ts` | policy drafts and validation |
| `office/src/components/agent-roles/AgentRoleBadges.tsx` | source, verification, concurrency and audit presentation |
| `office/src/styles/agent-roles.css` | token-based layout, responsive cards, focus-visible |

## Verification

- `npm run lint:typed` — PASS
- `npm run test` — PASS (59 files, 526 tests; 35 AgentRoles tests + 15 Settings)
- `npm run test:browser` — PASS (3 files, 4 real-Chromium component tests)
- `npm run test:a11y` — PASS (0 axe violations on the served Office shell; the
  fixture-core Agents axe scan is the surface-specific result)
- `npm run knip` — PASS (exit 0; 43 repository-wide unused-export warnings, none from changed AgentRoles files)
- `node e2e-browser/agent-roles-acceptance.mjs` — PASS, 24 checks, stateful
  fixture `/core-api`, real Chromium, 1440/834/390/320 px, EN/ES, axe at
  1440/834/390/320.
  Manifest: [agent-roles-office-2026-11-26/manifest.json](../evidence/agent-roles-office-2026-11-26/manifest.json).

The fixture follows `migrations/0089_agent_roles.sql`: every role requires tool
calls, `explorer`/`librarian`/`implementer`/`repairer` do not require structured
output, the Supervisor role is `Supervisor` and seeded disabled/unconfigured
with the migration's `SEEDED_DEFAULT` head source, the Supervisor policy default
no-progress trigger is 80%, and tool-call capability facts match the seeded
declarations. Core error shapes are reproduced: CSRF is a bodyless 403, a stale
revision is a 409 without a code, and the probe credential failure is a 409 with
`AGENT_CAPABILITY_PROBE_CREDENTIAL_REQUIRED`. Office displays `—` when Core
supplies no code; it does not invent one.

The browser journey is **fixture-only**: it uses a deterministic stateful
in-browser `/core-api` fixture, not a real Core, Compose stack, provider call or
credential. It exercises save/reset/stale/CSRF/offline/probe paths but does not
prove real-Core behavior. Live provider capability verification, real-Compose
browser acceptance, independent verification and the Quality Gate remain
`NOT_TESTED`.

## Not implemented or not tested

- agent sessions, context manifests, handoffs, per-role usage and reviewer-fleet
  execution;
- Supervisor findings/proposals, Supervisor runtime calls and Core decisions;
- editing the default route/policy revision (the default is displayed and
  reset is supported);
- real provider probe or paid inference (`NOT_TESTED`; no authorization
  envelope in this slice);
- real-Core browser acceptance for this surface (`NOT_TESTED`; fixture-core
  evidence only);
- runtime-policy reset and audit error/empty states are implemented but not
  covered by an explicit test (`NOT_TESTED` in the option matrix);
- independent verification, acceptance, merge or deployment (`NOT_CLAIMED`).
