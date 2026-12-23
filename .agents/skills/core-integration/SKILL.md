---
name: core-integration
description: Integrate a browser UI, CLI, Worker, Supervisor, Verifier, Reviewer, provider adapter, automation or external client with Software Factory Core through its authoritative contracts, APIs, leases, grants, receipts and projections. Use when adding or changing a Core consumer, API call, state projection, event flow, idempotent mutation or end-to-end product surface. Do not use for changing Core internals or durable policy; pair with core-engineering for those.
---

# Core integration

Use this skill when you consume Core rather than change its internal authority
model. It is a development procedure, not authority: it cannot grant tools,
scope, budgets, merge rights or acceptance. Load with
[rust-engineering](../rust-engineering/SKILL.md) for Rust clients, or
[react-typescript-engineering](../react-typescript-engineering/SKILL.md) and
[factory-office-design](../factory-office-design/SKILL.md) for Office.

## 1. Mental model

Core is the single source of truth for authoritative state, policy, leases,
grants, evidence and external effects. A consumer is untrusted input plus a
thin projection/execution adapter:

- Never write Core's database, files or in-memory state directly.
- Never reimplement scope, budget, risk, route, approval or Gate policy in a
  client, Worker, adapter or script.
- Never derive authority from model text, UI state, cached responses, local
  storage or a client-side flag. Authority comes only from Core responses,
  signed grants/capabilities or accepted runtime contracts.
- Treat Core projections as observations. Display loading, empty, stale,
  conflict, offline, recovery and error states truthfully; never fabricate
  progress, acceptance, availability or counters.
- Send only the fields the contract requires. Parse once into a validated typed
  value; map typed Core errors/status codes instead of parsing prose.
- Secrets, raw prompts, credentials, tokens and unbounded source bodies never
  enter logs, telemetry, events, URLs or client storage beyond the accepted
  local config/browser contract.

## 2. Choose the integration surface

Read the relevant ADRs/contracts and current implementation before coding. The
surface map is in [surface-map.md](references/surface-map.md). Prefer an
existing Core operation; if capability is missing, request a Core contract
change through its owner rather than bypassing Core.

- **Browser/Office**: same-origin Core API through the typed client; local
  direct access or the accepted private Tailscale Serve boundary; no
  client-side policy, no direct DB/storage, no decorative actions.
- **CLI/lifecycle**: Core HTTP APIs or explicit local lifecycle operations;
  no direct state writes; never accept a host-only bypass when Compose is the
  product path.
- **Worker**: assignment/lease/generation/attempt grant; provider session and
  tool events; workspace operations only through Supervisor with Core-issued
  operation grants; report exact candidate and evidence.
- **Supervisor/runtime broker**: service authentication + workspace capability
  + operation grants; named volumes/containers; no host mounts or shared
  authority path.
- **Verifier/Reviewer**: role identity/token; exact candidate/action/commit/
  tree/spec binding; oracle digest and receipts; semantic review always on per
  accepted policy.
- **Provider adapters/model gateway**: provider connection registry/config,
  model reservations/accounting, structured outputs; credentials stay in the
  trusted provider plane and never enter execution sandboxes or logs.
- **Tools/MCP**: Core tool gateway/catalog/grants only; never connect an agent
  directly to an MCP/browser/shell server outside the accepted contract.
- **Automation/scripts/tests**: use the same authenticated/public Core APIs as
  product consumers; fixture/test-support endpoints must remain test-only and
  never become a product dependency.

## 3. Procedure

1. **Identify the capability and owner.** Name the Core domain, API/contract,
   state machine, durable facts and required user-visible behavior. Locate the
   governing ADR/contract and existing tests.
2. **Decide existing API vs new Core contract.** Reuse an existing endpoint or
   event stream when possible. If a new Core endpoint/field/state transition is
   required, pair with [core-engineering](../core-engineering/SKILL.md), have
   the Core owner add it, and update the contract/types/tests atomically.
3. **Model the exact contract.** Use the repository's typed DTO/API definitions
   or generate/update them from the Core source of truth. Reject unknown fields
   when the contract does; do not silently accept legacy shapes.
4. **Establish identity per accepted policy.** Local single-user access,
   private-network/Tailscale boundary and internal service tokens follow the
   current ADRs/contracts. Never add a second auth mechanism, trust unverified
   identity headers or cache credentials outside the accepted store.
5. **Handle authority and lifecycle handshakes exactly.** Carry lease id,
   generation, attempt id, workspace capability, operation grant, idempotency
   key, expected revision/hash, reservation id, candidate SHA, oracle digest or
   approval digest wherever the contract requires them. Never reuse grants or
   approvals across attempts/candidates/parameters.
6. **Make mutations safe.** Use idempotency keys; treat a conflict/stale
   revision as a real conflict to refresh, not overwrite. Retry only operations
   proven idempotent; never blind-retry a paid model call, dispatch, lease
   claim or external effect with an unknown outcome. Surface `UNKNOWN`/blocked
   states truthfully.
7. **Project, don't invent.** Poll/stream events with cursors/pagination; keep
   large logs as artifacts; apply refreshes/backoff/offline recovery. A
   projection may simplify language but must preserve exact identity, state,
   counts, failure reason and absence semantics (`null` optional budgets =
   unlimited, not zero).
8. **Keep policy server-side.** Scope, exclusions, optional budgets, no-progress,
   provider routes, tool packs, risk and environment rules are Core policy.
   Clients display and forward values; they never add productivity caps, hide
   unavailable states or auto-approve actions.
9. **Handle configuration correctly.** Any new durable setting belongs in the
   accepted portable/runtime configuration contract and is owned by Core; a
   client must not persist a parallel source of truth. Local layout/preferences
   only when explicitly non-authoritative.
10. **Ship the consumer surface end to end.** For user-facing work, implement
    the actual Office/CLI experience: discoverability, loading, empty, error,
    offline, conflict, recovery and observability; call only real Core
    operations; follow accessibility/responsive/localization rules; request
    parity/tracker updates from the file owner.
11. **Test the boundary and real use.** Prove happy path, wrong identity/role,
    stale revision/lease, duplicate idempotency, missing/blocked prerequisites,
    offline/unknown outcome and resource cleanup. Use deterministic fixture
    Core/provider for repeatable E2E where appropriate and label it; then
    exercise the real Core/API path for runtime-visible changes. Report
    `NOT_TESTED`/`BLOCKED` rather than inferring a pass.

## 4. Consumer anti-patterns

Never do these:

- direct SQLite/file/state mutation or hidden admin endpoint from a client;
- business rules copied into Office, CLI, Worker, Supervisor or a script;
- client-side approval, auto-grant, cap, timeout, retry or risk decision;
- trusting model output, UI state, cached state or a client flag as authority;
- raw provider/MCP/Podman/GitHub socket access outside the accepted adapter;
- host filesystem, host credentials or host networking shortcuts;
- logging prompts/secrets/source bodies or putting secrets in URLs/events;
- legacy aliases/shims/dual-read in a consumer "for compatibility";
- temp/test-support APIs used by production UI or installed product;
- retrying unknown paid/effect outcomes or fabricating acceptance/progress.

## 5. Stop conditions

Stop and report if:

- the integration needs a new authority, role, policy or state transition that
  no accepted contract covers;
- the only path would write Core state directly, bypass Core policy or expose a
  host/credential boundary;
- the required Core API is missing — hand off a Core contract request instead of
  faking it client-side;
- a consumer would add a productivity cap, auth mechanism, encryption boundary
  or network exposure not accepted by ADR/contract;
- an outcome is `UNKNOWN`, a lease/grant/digest is stale, or evidence is missing;
- acceptance requires a paid provider call or external effect without explicit
  authorization;
- a shared contract/generated file/parity doc lies outside your ownership.

## 6. Evidence template

```text
Consumer:      <Office/CLI/Worker/Verifier/Reviewer/adapter/automation>
Core surface:  <endpoint/event/contract/adapter and exact version>
Authority:     <identity, lease/grant/approval/digest path>
Config:        <new durable fields in portable/runtime contract or none>
Behavior:      <projection/action and user-visible states>
Tests:         <focused/API/component/integration commands and results>
Real use:      <real Core/API/browser/process evidence or NOT_TESTED>
Negatives:     <wrong auth, stale revision, duplicate, unknown outcome, cleanup>
Out-of-scope:  <required Core/docs/parity patches handed to owners>
Residual:      <NOT_TESTED / BLOCKED / risks>
```

## 7. References

- [surface-map.md](references/surface-map.md) — orientation map of Core consumers,
  identities and handshakes.
- [consumer-checklist.md](references/consumer-checklist.md) — per-surface and
  negative-path checklist.

Normative anchors: [AGENTS.md](../../../AGENTS.md),
[ADR-0051](../../../docs/architecture/decisions/ADR-0051-core-configurable-kernel.md),
[local-config](../../../docs/contracts/local-config.md),
[agentic flow](../../../docs/contracts/agentic-flow.md),
[agent roles](../../../docs/contracts/agent-roles.md),
[environment plan](../../../docs/contracts/environment-plan.md),
[tool gateway](../../../docs/engineering/tool-gateway.md),
[structured model outputs](../../../docs/engineering/structured-model-outputs.md),
[core-engineering](../core-engineering/SKILL.md),
[rust-engineering](../rust-engineering/SKILL.md),
[react-typescript-engineering](../react-typescript-engineering/SKILL.md),
[factory-office-design](../factory-office-design/SKILL.md),
[office-feature-parity](../office-feature-parity/SKILL.md).
