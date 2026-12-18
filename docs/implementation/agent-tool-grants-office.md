# S6b — Tool grants, trusted catalog and Owner acquisition in Factory Office

**Status:** Implemented Office slice on branch
`factory/agent-tool-grants-office-20261125`, rebased on S2d `f6198104`
(auto-replan dispatch, Owner-gated arbitrary exec and Owner device authority). It consumes the
authenticated Core APIs through the generated ts-rs binding
`office/src/generated/agentTools.ts`, including `replan_handoff_id` and the Owner-device-session error code. It is
**implementer self-test evidence only**: no real Core policy revision, trusted
catalog, grant, Owner request, Campaign or provider call was exercised.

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
    `expectedRevision` and a required audit reason; the same validation runs
    before catalog source-trust policy writes, so an invalid projection cannot
    be persisted by adding or removing a trusted source; reset requires a reason and
    a confirmation; disabling requires an explicit consequence confirmation;
    a 409 keeps the prior projection and offers a reload. `NETWORK`, `SECRETS`
    and `EXECUTE_ARBITRARY` are locked to Owner disposition: the select is
    disabled, the UI explains that automatic would remove the Owner approval
    gate, local validation blocks a policy payload that would move one to
    automatic, and Core rejects the same payload with `AGENT_TOOL_INVALID`
    (verified by the rebased Core test). If Core ever returns such an invalid projection, Office shows it
    and offers a one-click Owner-disposition repair instead of hiding it.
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
  - **Owner requests**: pending Owner-gated requests with requested scope,
    policy revision and expiry; approve/deny requires a reason and confirmation;
    the effect states that a grant never grants delivery, PR or merge
    authorization and that a changed policy revision fails closed. The success
    notice is derived from `AgentToolRequestResolution`: approval is claimed
    only from `ownerRequest.state`/`request.state`, and grant issuance only when
    `resolution.grant !== null`. A no-grant approval is shown as approval
    without claiming a grant. Policy, reset, source register/trust, entry
    register and Owner decision require a real Owner device session; a
    bearer-only operator gets `OWNER_DEVICE_SESSION_REQUIRED`, which Office
    explains explicitly.
  - State filter, typed 401/403/404/409/503 messages, inline validation,
    offline notice, partial section failures, empty/loading states, EN/ES and
    1440/834/390/320 layouts.
- **Project repository boundary** — a new/empty Project configuration defaults
  the allowed-paths field to `.` (the disposable repository root) instead of
  demanding a file list. The UI explains that this is only the outer boundary;
  the Planner decides the exact WorkGraph unit paths and Office displays them
  read-only. An empty field submits `["."]` in both the Projects configuration
  form and the ProjectDetail suggested-capabilities path.
- **Campaign detail `agentRuntime` tab** — four additional sections backed by
  Campaign-scoped Core reads: read-only Planner unit paths from the frozen
  work graph (`paths` per unit, no edit control), temporary grants, acquisition
  requests (including
  `REPLAN_REQUIRED`/`ESCALATED`, the Core-provided `replan_handoff_id`, and an
  explicit fallback if a projection lacks it) and Campaign-filtered Owner
  requests with the same approve/deny boundary and resolution-derived notice.
  The component is keyed by Campaign and runtime refresh so no confirmation or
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
- `npm test` — 64 files / 597 tests, including MSW-backed API, policy, catalog,
  grant, owner-request, resolution and Campaign-integration tests, plus the
  null-grant negative path, the invalid-projection catalog guard, the
  Owner-device-session denials for policy/register/trust/approve, the `.`
  project-boundary default, and read-only plan unit paths.
- `npm run test:browser` — the tool-grant browser component layout/focus test.
- `npm run test:a11y` — the Office automated accessibility floor against the
  running Vite shell.
- `bash scripts/ci/check-agent-tools-generated.sh` — Rust-derived DTO drift gate
  inside the canonical development container.
- Core verification in the canonical container:
  `cargo test --locked -p factory-native --lib policy_rejects_an_unclassified_capability_and_inverted_ttl`
  and
  `cargo test --locked --features test-support --bin factory-core agent_role_and_policy_writes_enforce_browser_csrf`
  — both PASS; the latter covers Owner-device/CSRF denial and the protected-class
  auto rejection.
- `node office/e2e-browser/tool-grants-acceptance.mjs` — 21-check stateful
  `/core-api` fixture journey at `/tool-grants` and
  `/campaigns/c1?tab=agentRuntime`, axe at 1440/834/390/320 plus ES 320,
  returned-grant and null-grant approval paths, screenshots and a
  candidate-bound manifest under
  `docs/evidence/tool-grants-office-2026-11-26/`.

## S2d rebase note

This slice is rebased on `f6198104` and regenerated from its Rust DTOs. Core
now rejects moving `NETWORK`, `SECRETS` or `EXECUTE_ARBITRARY` to auto-grant
with `AGENT_TOOL_INVALID`; the rebased Core tests `policy_rejects_an_unclassified_capability_and_inverted_ttl` and
`agent_role_and_policy_writes_enforce_browser_csrf` pass. Owner-sensitive
policy/trust/register/decision handlers require a browser device session plus
CSRF and return `OWNER_DEVICE_SESSION_REQUIRED` otherwise. Re-run the generated
DTO drift gate if the Rust DTOs change again.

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
- **S2d follow-up validation.** This slice is rebased on `f6198104`; Core
  rejects the protected-class auto payload and requires an Owner device
  session. Real Core HTTP behavior was not exercised by the Office fixture.
- **Browser evidence** is implementation self-test only; it does not prove real
  Core truth, real trust, real grants, real CSRF enforcement or real Owner
  approval.
