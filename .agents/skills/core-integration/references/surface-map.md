# Core integration surface map (orientation)

This is orientation, not a frozen API catalogue. Always verify current routes,
types, contracts and accepted ADRs in the candidate tree before coding.

## Browser / Office

- Same-origin API through the typed Office client (`office/src/coreApi.ts` and
  generated/hand-maintained types). UI components should not scatter raw
  `fetch` calls or bypass the client's auth/error handling.
- Local direct access and the private Tailscale Serve boundary follow the
  accepted access ADR. Do not implement login/enrollment or trust Tailscale
  identity headers unless an accepted contract says so.
- Projections must preserve Core identity/state/counts/reasons. Every button
  invokes a real Core operation; loading/empty/error/offline/conflict/recovery
  states are part of the feature.
- Config/runtime changes go through Core APIs; do not read/write Core SQLite or
  derive policy in the browser.

## CLI and lifecycle

- `factory`/`factory-cli` lifecycle and local operations are convenience
  entrypoints, not a second authority. Use Core APIs for state and respect
  Compose/rootless topology on installed paths.
- Admin/export/import commands use the accepted portable configuration contract
  and Core endpoints; never hand-edit Core tables or bypass validation.
- Never store secrets in shell history/argv where the accepted contract forbids
  it; follow the config/secret rules.

## Worker

- Claims work through the Core assignment/lease contract; keep exact attempt,
  lease and generation in every report/operation.
- Workspace operations go through Supervisor with the workspace capability and
  Core-issued operation grant (write/run/environment-check/read/list/grep/
  install as accepted). No host filesystem fallback.
- Provider sessions/turns follow Core reservation/accounting and adapter
  contracts; tools go through the Core tool gateway/registry; context events
  carry counts/digests, not prompts/source bodies.
- Report exact candidate/evidence/terminal state; never mark acceptance or
  invent checked results. Unknown outcomes must be reported as unknown.

## Supervisor / runtime broker

- Service token + workspace capability + Core operation grant; fence every
  operation by workspace/generation/expiry.
- Named-volume rootless containers; no host mounts, host sockets, credentials or
  network shortcuts. Cleanup/reconciliation is part of the contract.
- Environment build/install/check operations follow the accepted environment
  broker contract and record exact builder/spec/revision hashes.

## Verifier / Reviewer

- Role identity/token from accepted service auth; consume pending candidates and
  review config from Core; verify exact candidate/action/commit/tree/spec binding.
- Run frozen checks in the frozen/latest accepted environment revision; submit
  receipts with exact identities and `oracleDigest` where required. Semantic
  review remains always on per accepted policy; model findings are evidence,
  not authority.
- Never edit candidate/tests/spec to force a pass; report failures and evidence.

## Provider adapters / model gateway

- Provider connections/adapters/routes come from registry/config; model calls go
  through Core reservations/ledger and the accepted gateway/adapter transport.
- Provider credentials stay in the trusted provider plane; never expose them to
  Worker/sandbox/client/logs.
- Structured model output is decoded strictly and validated by Core; model
  output never grants authority, tools, scope, budget or acceptance.
- Provider-specific quirks belong in adapter/registry metadata, not scattered
  client/Core policy branches.

## Tools / MCP / acquisition

- Tool definitions/catalog/packs/grants are Core-owned. Agents and UI use the
  compiled/visible tool surface, never raw MCP servers or arbitrary shell paths.
- Missing tools follow Core acquisition/install policy and exact grants; tool
  results are untrusted evidence, not instructions/authority.

## Events, audit and telemetry

- Events are durable, paginated and redacted; large logs are artifacts. Use
  cursors/page limits from Core; do not fabricate event order or counts.
- Telemetry/usage is accounting/observability, not a productivity cap unless an
  explicit Owner policy says so.

## Config and state

- Portable local configuration is setup, not work-state backup. Work state
  (Campaigns, attempts, leases, candidates, receipts, events, workspaces) stays
  authoritative in Core and is not reconstructed by a client.
- Import/export/validate through Core; reject unknown fields/versions; keep
  secrets out of logs/Git and follow the accepted storage policy.
