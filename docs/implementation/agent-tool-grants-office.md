# S6b — Tool grants, trusted catalog and Owner acquisition in Factory Office

**Status:** Implemented Office slice on branch
`factory/agent-tool-grants-office-20261125` (base `e1d54794`, the S2d Core
candidate). It consumes the S2d authenticated Core APIs through the generated
ts-rs binding `office/src/generated/agentTools.ts`. It is **implementer
self-test evidence only**: no real Core policy revision, trusted catalog, grant,
Owner request, Campaign or provider call was exercised. The S2d branch is still
being corrected for auto-replan; the Office slice must be rebased on its final
SHA before delivery.

**Authority:** [ADR-0050](../architecture/decisions/ADR-0050-tool-acquisition-and-temporary-grants.md),
the [agent roles contract §6.1](../contracts/agent-roles.md) and the
[Office parity matrix](../product/office-parity.json) CAP-069.

## Delivered surface

- **`/tool-grants`** — a dedicated Office route in the workspace navigation:
  - **Deployment acquisition policy**: enabled state, all nine capability
    classes with an explicit automatic/Owner disposition, trusted-source set
    drawn from the catalog, max grants per attempt, default and maximum TTL,
    replan bound and missing-tool action. Every field shows its
    `source_manifest` value (`SEEDED_DEFAULT`/`OWNER`), the exact revision, the
    saved actor/reason and the seeded default revision. Save sends the exact
    `expectedRevision` and a required audit reason; reset requires a reason and
    a confirmation; disabling requires an explicit consequence confirmation;
    a 409 keeps the prior projection and offers a reload. Every class that the
    effective seeded default Owner-gates is visibly marked Owner-only, with a
    warning if the Owner selects automatic instead.
  - **Trusted catalog**: registered source list with catalog trust and policy
    trust shown separately; registration always creates an untrusted source;
    trust requires a reason and confirmation and is labelled one-way; removing
    a source from the policy trusted sources is a distinct, audited policy
    write and never claims to withdraw catalog trust. Catalog entries are
    read-only and show class, read-only/side-effect flags, roles, enabled state,
    default scope and schema digest.
  - **Temporary grants**: list filtered by Campaign, attempt, tool and Core
    state; exact Campaign/role/session/attempt/Work Unit/tool/source/class/
    scope/TTL/policy revision visible; revoke only for `ACTIVE` with a required
    reason and confirmation; terminal states remain visible.
  - **Owner requests**: pending `NETWORK`/`SECRETS` requests with requested
    scope, policy revision and expiry; approve/deny requires a reason and
    confirmation; the effect states that a grant never grants delivery, PR or
    merge authorization and that a changed policy revision fails closed.
  - State filter, typed 401/403/404/409/503 messages, inline validation,
    offline notice, partial section failures, empty/loading states, EN/ES and
    1440/834/390/320 layouts.
- **Campaign detail `agentRuntime` tab** — three additional sections backed by
  Campaign-scoped Core reads: temporary grants, acquisition requests (including
  `REPLAN_REQUIRED`/`ESCALATED`, the Core-provided `replan_handoff_id` when the
  S2d correction exposes it, and an explicit fallback when the current base does
  not) and
  Campaign-filtered Owner requests with the same approve/deny boundary. The
  component is keyed by Campaign and runtime refresh so no confirmation or
  projection crosses Campaigns.

## Core operations consumed

`GET /agent-tools/policy`, `PUT /agent-tools/policy`,
`POST /agent-tools/policy/reset`, `GET /agent-tools/policy/audit`,
`GET/POST /agent-tools/catalog/sources`,
`POST /agent-tools/catalog/sources/{id}/trust`, `GET /agent-tools/catalog`,
`GET /agent-tools/grants`, `POST /agent-tools/grants/{id}/revoke`,
`GET /agent-tools/requests`, `GET /agent-tools/owner-requests`,
`POST /agent-tools/owner-requests/{id}/decision`.

Office does not expose `POST /agent-tools/requests/resolve`: a tool request is a
model/Core acquisition path, not an Owner control, and giving the browser a
button that pretends to request a tool would invent authority.

## Verification run in this slice

- `npm run typecheck`, `npm run build`, `npm run lint`, `npm run lint:typed`,
  `npm run knip`.
- `npm test` — 63 files / 581 tests, including new MSW-backed API, policy,
  catalog, grant, owner-request and Campaign-integration tests.
- `npm run test:browser` — the tool-grant browser component layout/focus test.
- `bash scripts/ci/check-agent-tools-generated.sh` — Rust-derived DTO drift gate
  inside the canonical development container.
- `node office/e2e-browser/tool-grants-acceptance.mjs` — stateful `/core-api`
  fixture journey at `/tool-grants` and
  `/campaigns/c1?tab=agentRuntime`, axe at 1440/834/390/320, EN/ES,
  screenshots and a candidate-bound manifest under
  `docs/evidence/tool-grants-office-2026-11-26/`.

## Rebase checklist for the final S2d SHA

1. Rebase this branch onto the final S2d commit. The current base is
   `e1d54794`; the S2d worktree still has uncommitted auto-replan changes.
2. Regenerate `office/src/generated/agentTools.ts` with
   `scripts/ci/check-agent-tools-generated.sh`. The expected final record adds
   `replanHandoffId`; `ToolRequestList` already reads it defensively.
3. Update `toolPolicyViewFixture.defaultPolicy` to the final Core default. The
   in-progress correction makes `EXECUTE_ARBITRARY` Owner-gated in addition to
   `NETWORK`/`SECRETS`; the UI marks every default Owner-gated class
   dynamically, but the policy-save test expectation and the seed policy in
   the e2e fixture must match the final values.
4. Add `replanHandoffId` to the e2e request fixture and change the Campaign
   check from the no-id fallback to the Core replan handoff id.
5. Rerun the Office quality lane, the generated drift gate and the browser
   journey; bind the evidence manifest to the new exact candidate SHA/tree.

## Exact gaps / NOT_TESTED

- **No real Core.** The S2d routers, database writes, typed API errors and CSRF
  middleware were not started. The browser journey uses a deterministic fixture
  that reproduces the DTO shapes and status codes. Real policy/catalog/grant/
  Owner-request behavior against Core is `NOT_TESTED`.
- **No real Campaign or provider.** The Campaign runtime integration is fixture
  data; no preparation, WorkGraph, attempt, Worker, gateway grant validation,
  provider call, paid inference or credential was used.
- **No independent verification or Quality Gate.** The tests and browser
  journey are implementer self-tests. No reviewer, verifier, acceptance oracle
  or Quality Gate ran on this candidate.
- **Campaign-scoped policy editing is not exposed.** Core supports a Campaign
  policy scope (including inherited views), but this Office slice edits the
  deployment policy only. It does not hide a value; it simply does not provide a
  Campaign-scope editor. That remains a follow-up if real Campaigns need it.
- **Catalog tool-entry registration is not exposed.** Core supports
  `POST /agent-tools/catalog`; S6b lists immutable entries but does not offer an
  entry editor. Source registration/trust and policy trust are the Owner
  controls in this slice.
- **Trust withdrawal.** Core forbids withdrawing catalog trust in place. Office
  therefore offers the only truthful revoke path: removing the source from the
  policy `trusted_sources` and explaining that catalog trust remains.
- **S2d final SHA.** The S2d branch was still being corrected for auto-replan
  when this slice was implemented. The final rebase and any DTO/API adjustment
  are pending.
- **Browser evidence** is implementation self-test only; it does not prove real
  Core truth, real trust, real grants, real CSRF enforcement or real Owner
  approval.
