# Agent-role Office acceptance evidence — 2026-11-26

**Tested candidate:** `014defb68e9961bdaed5ff5b6658206119ac65f3` (`fix(office): scope agent-role dirty, audit and probe state`).
**Tested tree:** `1a109cd504b0a10c47e8a8b6af097aca4b01097d`.
The evidence commit that adds this record and the manifest is a
documentation-only child of the tested candidate.
**Surface:** `/settings?tab=agents`.
**Result:** implementer self-test `PASS` for the fixture-core browser journey.
This is **not** independent acceptance, **not** a real-Core/Compose result,
**not** live provider verification and **not** a Quality Gate decision.

## Command

```sh
# From office/ in the canonical development container.
FACTORY_CANDIDATE_SHA="014defb68e9961bdaed5ff5b6658206119ac65f3" \
FACTORY_CANDIDATE_TREE="1a109cd504b0a10c47e8a8b6af097aca4b01097d" \
  node e2e-browser/agent-roles-acceptance.mjs
```

The journey starts the real Office Vite application, launches real Chromium and
intercepts every `/core-api` request with a stateful deterministic fixture. It
does not start Core, contact a provider, use a credential or run paid inference.
The fixture banner is visible in every screenshot.

The fixture follows `migrations/0089_agent_roles.sql`: every role requires tool
calls; `explorer`, `librarian`, `implementer` and `repairer` do not require
structured output; the Supervisor role is `Supervisor` and seeded
disabled/unconfigured with the migration's `SEEDED_DEFAULT` head source; the
Supervisor policy default no-progress trigger is 80%; and the capability facts
match the seeded declarations. Core error shapes are reproduced: bodyless CSRF
403, stale revision 409 without a code, and probe credential failure 409 with
`AGENT_CAPABILITY_PROBE_CREDENTIAL_REQUIRED`.

## Coverage

24 checks passed:

- complete 16-role matrix, state/source/concurrency/capability summaries;
- every route, limit, timeout, retry, concurrency and fallback control plus the
  read-only tool-pack reason, default route values (including `baseUrl`) and
  per-field effective value/source;
- inline validation that never calls Core and moves focus to the first invalid
  field;
- effective-route save with exact `expectedRevision` and no `toolPack` field;
- bodyless 403 CSRF failure shown without an invented code and retried;
  code-less 409 stale revision with exact reload;
- role reset only after confirmation; disable confirmation; a second
  `Save revision` cannot bypass either explicit confirmation;
- cross-role isolation: a stale error from role A is not shown on role B or
  after refresh;
- unsaved-edit confirmation when switching roles, refreshing or reloading a
  dirty revision; runtime/Supervisor draft protection; a concurrent refresh is
  disabled and issues one request;
- capability probe success with authorization calls/token bounds/cost,
  measured usage, `usageKnown` and applied flag; probe credential failure 409
  with its typed code; no credential in rendered content;
- the probe names the saved route, explains a disabled action, and a saved
  provider/model change drops the previous result;
- runtime policy: all fields, exact boundary validation, save and default values;
- Supervisor policy: all triggers/modes/limits, exact boundary validation, trigger-required validation,
  enable confirmation, save and reset; explicit CTA to configure/probe the
  Supervisor role route before enabling;
- empty registry without invented roles;
- offline refresh keeps the last projection and recovers through retry;
- EN/ES render (including “Fallo cerrado”);
- keyboard Tab focus with a visible outline;
- no horizontal overflow at 1440, 834, 390 and 320 px; role cards replace the
  table below 900 px, hidden headers are replaced by accessible cell labels,
  and the matrix remains a focusable horizontal scroll region above that width;
- axe WCAG 2.2 A/AA automated scans at 1440, 834, 390 and 320 px: 0 violations (0 serious/critical);
- no unexpected console, page or HTTP failures.

The per-option matrix is in
[`agent-roles-office-2026-11-26/matrix.md`](agent-roles-office-2026-11-26/matrix.md);
rows marked `NOT_TESTED` are not claimed.

Screenshots: `agent-roles-1440.png`, `agent-roles-390.png`,
`agent-roles-320.png`, `agent-roles-es-1440.png`,
`agent-roles-probe-1440.png`.

## Gate results at the tested candidate

| Gate | Result | Scope |
|---|---|---|
| `npm run lint:typed` | PASS | typed ESLint, zero warnings |
| `npm run test` | PASS | 59 files, 526 tests |
| `npm run test:browser` | PASS | 3 files, 4 real-Chromium component tests |
| `npm run test:a11y` | PASS | 0 axe violations on the served Office shell; without Core it scans the connection gate, not the Agents tab |
| `npm run knip` | PASS (exit 0) | 43 repository-wide unused-export warnings; no AgentRoles/fixture/re-export warning added |
| `npm run typecheck` | PASS | strict TypeScript |
| `npm run build` | PASS | production Vite build |
| scoped `biome check` on changed files | PASS | generated ts-rs files excluded |
| `node e2e-browser/agent-roles-acceptance.mjs` | PASS | 24/24 fixture-core browser checks |

Repository-wide `npm run lint` is not a required gate for this task; at the base
candidate it flags the checked-in generated `src/generated/*.ts` formatting,
which must remain byte-identical to the Rust ts-rs output. This slice did not
change that policy or those generated files.

## Not tested

- Real Core, Compose, Worker, Supervisor or provider execution.
- Live capability probe, credential handling, paid inference or model quality.
- Handoff ledger, supervision findings/proposals, per-role usage, reviewer-fleet
  execution or Supervisor decisions (not implemented by this slice).
- Editing the default route/policy revision (defaults are displayed; reset is
  supported).
- Runtime-policy reset and audit error/empty/retry states are implemented but
  not covered by an explicit test; the option matrix marks them `NOT_TESTED`.
- Independent verification, security review, acceptance, merge or deployment.
