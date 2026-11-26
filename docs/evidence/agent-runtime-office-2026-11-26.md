# Campaign agent-runtime Office evidence — 2026-11-26

**Tested candidate:** `2c677d2967f15d97b1c16f9cbec713cb0fdc9ed5`
(`fix(office): bind runtime mutations to the routed Campaign`, with the
scoped test-helper hardening, rebased onto Core `daf45385`).
**Tested tree:** `3059fa9786145644dc31acf47e318f4a4be17d89`.
The evidence commit that adds this record is a documentation-only child of the
tested candidate.
**Surface:** `Campaign detail → Agent runtime`
(`/campaigns/:campaignId?tab=agentRuntime`).
**Result:** implementer self-test `PASS` for the component, browser and
fixture-core Chromium journeys. This is **not** independent acceptance, a real
Core Campaign, a real preparation, a provider run or a Quality Gate decision.

## Command

```sh
# From office/ in the canonical development container.
FACTORY_CANDIDATE_SHA=2c677d2967f15d97b1c16f9cbec713cb0fdc9ed5 \
FACTORY_CANDIDATE_TREE=3059fa9786145644dc31acf47e318f4a4be17d89 \
  node e2e-browser/campaign-agent-runtime-acceptance.mjs
```

The journey starts the real Office Vite application, launches real Chromium and
intercepts every `/core-api` request with a stateful deterministic fixture. It
does not start Core, contact a provider, use a credential or run paid inference.
The fixture banner is visible in every screenshot.

## Gates run

| Gate | Result | Count / note |
|---|---|---|
| `npm run typecheck` | PASS | `tsc --noEmit` |
| `npm run lint` | PASS | Biome, generated files excluded from formatting |
| `npm run lint:typed` | PASS | ESLint, zero warnings |
| `npm test` | PASS | 60 files / 546 tests |
| `npm run test:browser` | PASS | 4 files / 6 tests |
| `npm run test:a11y` | PASS | real Chrome axe floor on the Office shell |
| `npm run build` | PASS | 1,703.05 kB JS / 182.59 kB CSS production build |
| `npm run knip` | PASS (exit 0) | existing repository-wide unused-export warnings remain |
| `scripts/ci/check-agent-runtime-generated.sh` | PASS | generated binding identical to the Rust ts-rs export |
| `campaign-agent-runtime-acceptance.mjs` | PASS | 14 checks, axe 0 serious/critical at 1440/834/390/320; screenshots and empty console/page/HTTP failure arrays recorded |

The integrated `scripts/ci/quality-harness.sh` wrapper was not used as a
single pass because its Python scenario-runner lane fails in this container on
the pre-existing `test_intake_context_order.PerRequestContextTests` fixture-read
test. The Office gates above were run individually. That Python failure is not
attributed to this change and remains `NOT_TESTED` for this lane.

## Coverage

- Agent runtime tab discoverable from Campaign detail; deep link
  `?tab=agentRuntime`.
- Campaign A→B navigation drops an open prepare confirmation, selected
  handoff, supervision decision and notices; the confirmation names the
  Campaign and a stale target never reaches Core.
- Preparation: state gate (AUTHORIZED, stage/pause/handoff/open-count), exact
  disabled reason, cost/effect confirmation including the live inference
  admission gate, focus to the confirm control, authenticated POST with CSRF,
  refreshed stage and open-handoff ledger count.
- Frozen facts, per-role sessions, identities/principals, route and definition
  revisions, tool packs, read-only authority reason and write leases.
- Handoff ledger: route, task/schema, state, risk/assurance, spec/graph
  revisions, reviewer role, lease/generation, timing, envelope JSON, Core
  truncation flags, receipts, refresh/replay detail reload, typed out-of-Campaign
  404, replay and confirmed cancellation with a required reason.
- Supervision: findings, proposals, decisions, `OWNER_REQUIRED`/`PENDING`/
  `APPLIED`/`REJECTED`/`DEFERRED`/`EXPIRED` states, owner-only confirmation and
  required reason; the fixture requires an Owner device cookie as well as CSRF.
- Scheduler limits with per-field sources and the explicit non-productivity-cap
  wording; streaming/non-streaming liveness explanations.
- Per-role usage with measured totals and `UNMEASURED` calls; no estimation.
- Loading, empty, typed error, partial section failure, offline, stale and retry.
- EN/ES; responsive 1440/834/390/320; keyboard focus; axe WCAG 2.2 A/AA.
- No unexpected console, page or HTTP failure in the fixture journey.

## Not tested

- Real Core and a real Campaign: `NOT_TESTED`.
- Real `POST /campaigns/{id}/agent-runtime/prepare`: `NOT_TESTED`.
- Provider/model call, credential and paid inference: `NOT_TESTED`.
- Autonomous intake cutover, old-path removal, real owner decision and
  independent acceptance: `NOT_TESTED`.
- Independent verification and the Quality Gate: `NOT_CLAIMED`.

Screenshots: `agent-runtime-1440.png`, `agent-runtime-834.png`,
`agent-runtime-390.png`, `agent-runtime-320.png`,
`agent-runtime-es-1440.png`.
