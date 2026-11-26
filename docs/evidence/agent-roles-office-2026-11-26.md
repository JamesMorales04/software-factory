# Agent-role Office acceptance evidence — 2026-11-26

**Tested candidate:** `0386932b0c1be228f97dcf3db8628a1822073b04`
(`feat(office): add agent roles and policies settings surface`). The evidence
commit that adds this record and the manifest is a documentation-only child of
the tested candidate.
**Surface:** `/settings?tab=agents`.
**Result:** implementer self-test `PASS` for the fixture-core browser journey.
This is **not** independent acceptance, **not** a real-Core/Compose result,
**not** live provider verification and **not** a Quality Gate decision.

## Command

```sh
# From office/ in the canonical development container.
FACTORY_CANDIDATE_SHA="0386932b0c1be228f97dcf3db8628a1822073b04" \
  node e2e-browser/agent-roles-acceptance.mjs
```

The journey starts the real Office Vite application, launches real Chromium and
intercepts every `/core-api` request with a stateful deterministic fixture. It
does not start Core, contact a provider, use a credential or run paid inference.
The fixture banner is visible in every screenshot.

## Coverage

19 checks passed:

- complete 16-role matrix, state/source/concurrency/capability summaries;
- every route, limit, timeout, retry, concurrency and fallback control plus the
  read-only tool-pack reason and default-route values;
- inline validation that never calls Core;
- effective-route save with exact `expectedRevision` and no `toolPack` field;
- typed 403 CSRF failure and retry; typed 409 stale revision and exact reload;
- role reset only after confirmation; disable confirmation;
- capability probe success with authorization calls/token bounds/cost,
  measured usage, `usageKnown` and applied flag; typed 403 probe failure; no
  credential in rendered content;
- runtime policy: all fields, range validation, save and default values;
- Supervisor policy: all triggers/modes/limits, trigger-required validation,
  enable confirmation, save and reset;
- empty registry without invented roles;
- offline refresh keeps the last projection and recovers through retry;
- EN/ES render;
- keyboard Tab focus with a visible outline;
- no horizontal overflow at 1440, 834, 390 and 320 px; role cards replace the
  table below 900 px and the matrix remains a focusable horizontal scroll region
  above that width;
- axe WCAG 2.2 A/AA automated scan: 0 violations (0 serious/critical);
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
| `npm run test` | PASS | 59 files, 511 tests |
| `npm run test:browser` | PASS | 3 files, 4 real-Chromium component tests |
| `npm run test:a11y` | PASS | 0 axe violations on the served Office shell; without Core it scans the connection gate, not the Agents tab |
| `npm run knip` | PASS (exit 0) | existing unused-export warnings only; no new unused file/dependency |
| `npm run typecheck` | PASS | strict TypeScript |
| `npm run build` | PASS | production Vite build |
| scoped `biome check` on changed files | PASS | generated ts-rs files excluded |
| `node e2e-browser/agent-roles-acceptance.mjs` | PASS | 19/19 fixture-core browser checks |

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
- Independent verification, security review, acceptance, merge or deployment.
