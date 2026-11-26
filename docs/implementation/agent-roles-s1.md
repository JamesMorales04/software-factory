# Agent-per-role Core foundation (S1)

**Status:** implemented Core/DB/API/type foundation, implementer self-test only.
No runtime agent session, handoff, Lead state machine or Office matrix is
implemented by this slice. Nothing here grants authority, budget, tools,
authorization, candidate acceptance or delivery.

**Base:** `eae7431a` (branch `factory/agent-roles-core-20261125`).
**Migration:** `migrations/0089_agent_roles.sql`.
**DTO surface:** `native/src/agent_roles.rs` → `office/src/generated/agentRoles.ts`.

## Architecture-review corrections (P1)

This slice incorporates the P1 review without widening S1 scope:

- Timeout, retry, handoff TTL and output bounds are visible liveness/transport
  configuration. They are not productivity caps and no code stops a progressing
  call; the deterministic no-progress breaker remains the only automatic stop.
- Role authority, tool packs and output schemas are code-owned. The Owner route
  input has no `toolPack`; a payload that supplies one is rejected.
- The reviewer mapping preserves `functional, architecture, code_quality,
  security, testing, operability`; `semantic_reviewer` is a distinct execution
  role, not a Gate reviewer specialization. Frozen plans are untouched.
- Model capabilities are declared and separately verified with `verified_at`,
  `verification_source` and `evidence_ref`. Required unverified capabilities
  fail with `ROLE_CAPABILITY_UNVERIFIED`.
- REPLAN is documented as a Core-started Planner handoff. Core authors no
  WorkGraph and accepts no plan without a Planner receipt.
- `PROPOSAL_ONLY` never lets the Lead apply a Supervisor proposal; only the
  Owner decides. The typed guard and negative test exist before any runtime.
- Handoff replay checks schema, then key + canonical digest, then expiry/lease/
  state; a receipt carries `replayed`. The unique index and pure admission
  contract are prepared; no runtime is claimed.
- The runtime policy carries the handoff TTL; risk/assurance are Core echoes.
- Every effective route field has a source, and limits use strictest-wins
  visibility (`POLICY_CEILING` / `MODEL_CAPABILITY`).
- The `supervisor` agent role does not rename the `factory-supervisor` service.

## Purpose

The existing `ExecutionProfile` freezes three model-backed roles
(`lead`, `implementer`, `semanticReviewer`). The approved topology needs
independent identities, routes, tool packs and policies per role. This slice
provides the durable Core-owned registry and configuration those later runtime
lanes consume.

Decision mechanisms:

- role registration, revisions, defaults, bounds, capability checks, fallback
  permission, concurrency derivation and audit: `DETERMINISTIC`;
- future Supervisor findings/interventions: `HYBRID` (model proposes, Core
  validates and applies, deterministic no-progress remains the hard stop);
- no model can create, widen or validate any value in this slice.

## Canonical role registry

Roles are data rows in `agent_role_definitions`, not Rust enum variants. Adding
a role is a data migration: insert the definition, a first `DEFAULT` route
revision and a head row. Runtime behaviour derives from the row's capabilities
and tool pack.

Seeded roles:

| Role | Class | Structured output | Tool pack | Writes artifacts | Reviewer |
|---|---|---:|---|---:|---:|
| `lead` | COORDINATION | yes | SUPERVISION | no | no |
| `triage` | ASSESSMENT | yes | INTAKE | no | no |
| `planner` | PLANNING | yes | PLANNING | no | no |
| `spec_manager` | SPECIFICATION | yes | SPEC | no | no |
| `explorer` | DISCOVERY | no | DISCOVERY | no | no |
| `librarian` | DISCOVERY | no | DISCOVERY | no | no |
| `implementer` | IMPLEMENTATION | no | IMPLEMENTATION | yes | no |
| `repairer` | REPAIR | no | IMPLEMENTATION | yes | no |
| `semantic_reviewer` | REVIEW | yes | REVIEW | no | yes |
| `reviewer_functional` | REVIEW | yes | REVIEW | no | yes |
| `reviewer_architecture` | REVIEW | yes | REVIEW | no | yes |
| `reviewer_code_quality` | REVIEW | yes | REVIEW | no | yes |
| `reviewer_security` | REVIEW | yes | REVIEW | no | yes |
| `reviewer_testing` | REVIEW | yes | REVIEW | no | yes |
| `reviewer_operability` | REVIEW | yes | REVIEW | no | yes |
| `supervisor` | SUPERVISION | yes | SUPERVISION | no | no |

`reviewer_code_quality` is included because the existing Quality Gate already
requires `CODE_QUALITY`; the handoff's five reviewer names are all present.

## Persistence

| Table | Meaning |
|---|---|
| `agent_role_definitions` | Canonical role identity, class, capability flags, allowed/default tool packs, sort order. |
| `agent_model_capabilities` | Core-declared `(provider, model)` capability facts plus separate verification (`verified_at`, `verification_source`, `evidence_ref`). A required capability is executable only when verified. |
| `agent_role_route_revisions` | Immutable revision per role with all effective route values and `source` (`DEFAULT`/`EXPLICIT`). Tool packs are code-owned and never caller-selected. |
| `agent_role_route_heads` | Current effective revision, explicit default revision, source and update time. A reset repoints the head to the default revision. |
| `agent_runtime_policy_revisions` | Immutable global runtime policy revisions, including the handoff TTL. |
| `agent_supervisor_policy_revisions` | Immutable Supervisor policy revisions. |
| `agent_policy_heads` | Current/default revision for `runtime` and `supervisor`. |
| `agent_handoffs` | Prepared replay identity table. S1 writes no handoff; the unique `(campaign_id, idempotency_key)` and canonical digest contract are ready for the runtime lanes. |
| `agent_config_audit` | Append-only audit of role/policy changes. |

Revisions and audit are protected by SQLite triggers; a direct `UPDATE`/`DELETE`
on a revision or audit row aborts. No credential or secret enters these tables.

### Explicit defaults

Every role has a seeded `DEFAULT` revision and every policy has a seeded default
revision. The defaults are data, visible through the API and editable through
dedicated default endpoints. There are no hidden constants for provider, model,
base URL, limits, retries, fallback, concurrency or trigger values.

Seeded role defaults are deliberately disabled and unconfigured
(`enabled = false`, empty provider/model/base URL). Core does not assume a
provider, model or credential. Editing a default is audited; resetting an
override returns exactly the current default revision.

## Route values

Each role route exposes:

`enabled`, `provider`, `model`, `baseUrl`, `thinking`
(`default|low|medium|high`), `maxInputTokens`, `maxOutputTokens`,
`timeoutSeconds`, `maxRetries`, `toolPack`, `maxConcurrency`,
`fallbackPolicy` (`FAIL_CLOSED|DECLARED_ROUTE`) and an optional explicit
`fallback` route.

The role definition — authority flags, allowed/default tool pack, structured
output and tool-call requirements — is code-owned and immutable through this
API. The writable `AgentRoleRouteInput` deliberately has no `toolPack` field; a
request that supplies one is rejected. A `PUT` can change route/policy/enabled/
default values, never a tool pack or authority.

Every read returns:

- `configuredRoute` — the exact stored revision value;
- `effectiveRoute` — the value runtime must use, applying the strictest of the
  configured value, the global policy ceiling and the declared model limits;
- `defaultRoute` — the explicit fallback revision a reset returns;
- `source` / `isDefault` — whether the effective revision is an explicit
  override or the stored default;
- `fieldSources` — per-field provenance (`EXPLICIT`, `DEFAULT`,
  `POLICY_CEILING`, `MODEL_CAPABILITY`, `ROLE_DEFINITION`); no derived or
  tightened value is hidden;
- `revision`, `defaultRevision`, timestamps;
- resolved `capabilities` with declared and verified facts;
- `executable` plus typed `blockers`;
- `effectiveMaxConcurrency` and `concurrencyLimitSource`.

A stored route is never rewritten on read. If a provider is later disabled or a
credential removed, the route becomes non-executable with explicit blockers.
Token limits and concurrency use `strictest wins`: the visible `effectiveRoute`
is capped by the declared model limit or global policy ceiling, and
`fieldSources` names the stricter source.

## Validation (fail-closed)

Writes reject:

- unknown role, invalid slug, contradictory definition flags;
- a tool pack not allowed for the role, or `IMPLEMENTATION` on a read-only role;
- an enabled route without provider and model;
- a provider that is not configured or is disabled;
- a model the provider connection does not advertise;
- a `(provider, model)` with no declared capability;
- a required capability that is declared but not verified, or verified as
  unsupported (`ROLE_CAPABILITY_UNVERIFIED` / capability unsupported);
- input/output bounds above the declared model capability;
- zero/out-of-range limits, timeout, retries or concurrency;
- a malformed/non-HTTPS base URL (loopback HTTP is allowed);
- `FAIL_CLOSED` with a fallback route, or `DECLARED_ROUTE` without one;
- a fallback identical to the primary route;
- a declared fallback when the global runtime policy is `FAIL_CLOSED`;
- an unavailable fallback provider/model/capability.

Reads evaluate current provider facts and return `blockers` rather than silently
choosing another route. Typed API error codes include
`AGENT_ROLE_UNKNOWN`, `AGENT_ROLE_INVALID`,
`AGENT_MODEL_CAPABILITY_UNSUPPORTED`, `AGENT_MODEL_CAPABILITY_UNKNOWN`,
`AGENT_PROVIDER_NOT_CONFIGURED`, `AGENT_PROVIDER_DISABLED`,
`AGENT_FALLBACK_NOT_PERMITTED`, `AGENT_FALLBACK_INVALID`,
`ROLE_CAPABILITY_UNVERIFIED` and
`AGENT_SUPERVISOR_ROUTE_NOT_EXECUTABLE`.

Capability verification is separate from declaration. A row may declare
structured output/tool calls and still be non-executable until a non-empty
`verified_at`, `verification_source` and `evidence_ref` exist. The seeded
`opencode` row is intentionally declared but unverified; it fails closed with
`ROLE_CAPABILITY_UNVERIFIED`. The verified seeds cite the existing live smoke
and Worker UAT evidence files.

## Global runtime policy

`agent_runtime_policy` is versioned and visible/editable:

- `maxImplementerConcurrency` (1–32);
- `maxReviewerConcurrency` (1–32);
- `defaultTimeoutSeconds` (1–3600);
- `defaultMaxRetries` (0–10);
- `handoffTtlSeconds` (1–86400);
- `noProgressThresholdPercent` (1–100);
- `fallbackMode` (`FAIL_CLOSED` | `PER_ROLE_DECLARED`).

The timeout, retry and TTL values are liveness/transport configuration, not
productivity caps. They are visible and editable; no code path silently lowers
them or stops a call that is progressing. The no-progress **breaker** remains
the existing deterministic Campaign stop. The threshold is configuration for
observation/Supervisor triggering; it cannot disable or weaken the breaker.
Effective concurrency is `min(role.maxConcurrency, policy bound)` for
implementers/repairers and reviewers, and is returned explicitly with its
source.

## Supervisor policy

`supervisor_policy` is versioned and visible/editable:

- `enabled`;
- `triggers.stageTransition`, `triggers.reviewerBlocked`;
- optional `triggers.failedAttemptsThreshold`, `triggers.repairThreshold`,
  `triggers.noProgressPercent`;
- `maxInterventionsPerCampaign` (0–100; positive when enabled);
- `interventionMode` (`PROPOSAL_ONLY` | `PROPOSAL_WITH_BOUNDED_PAUSE`);
- `cooldownSeconds` (0–86400; positive for a bounded pause);
- `escalateToOwner`.

The Supervisor model route is the `supervisor` role route. The policy view
embeds that effective route, its revision, executability and blockers. Enabling
the Supervisor fails closed unless the route is executable. The Supervisor
proposes; Core validates and applies. It never mutates authority, budgets,
leases, candidate acceptance or delivery.

`PROPOSAL_ONLY` means only the Owner decides. The Lead never applies a
Supervisor proposal in either mode. `PROPOSAL_WITH_BOUNDED_PAUSE` lets Core
apply a bounded pause only; every other action still requires the Owner. The
deterministic `authorize_supervisor_intervention` boundary and its negative
tests encode this now, before any runtime Supervisor exists.

The role named `supervisor` is an agent role. It does not rename the
`factory-supervisor` sandbox/Integrator service or move its authority.

## Core API

All endpoints are Owner-authenticated with the existing bearer token and browser
session/CSRF middleware. Mutations use the same browser CSRF enforcement as the
rest of the Office API; the actor recorded in audit is the authenticated
operator principal.

| Method | Path | Purpose |
|---|---|---|
| GET | `/agent-roles` | All role views. |
| GET | `/agent-roles/model-capabilities` | Declared and verified model capabilities. |
| GET | `/agent-roles/{role}` | One role view. |
| PUT | `/agent-roles/{role}` | Append an explicit route revision; body `{expectedRevision, route}`. `route` is `AgentRoleRouteInput` and has no `toolPack`. |
| PUT | `/agent-roles/{role}/default` | Append a default route revision; body `{expectedDefaultRevision, route}`. |
| POST | `/agent-roles/{role}/reset` | Repoint the effective head to the default revision. |
| GET | `/agent-roles/{role}/audit` | Last 100 role audit entries. |
| GET | `/agent-policies` | Runtime and Supervisor policy views. |
| PUT | `/agent-policies/runtime` | Append an explicit runtime policy; body `{expectedRevision, policy}`. |
| PUT | `/agent-policies/runtime/default` | Append a default runtime policy; body `{expectedDefaultRevision, policy}`. |
| POST | `/agent-policies/runtime/reset` | Reset runtime policy to its default. |
| GET | `/agent-policies/runtime/audit` | Last 100 runtime policy audit entries. |
| PUT | `/agent-policies/supervisor` | Append an explicit Supervisor policy. |
| PUT | `/agent-policies/supervisor/default` | Append a default Supervisor policy. |
| POST | `/agent-policies/supervisor/reset` | Reset Supervisor policy to its default. |
| GET | `/agent-policies/supervisor/audit` | Last 100 Supervisor policy audit entries. |

Stale revisions return `409`. Unknown roles return `404` with
`AGENT_ROLE_UNKNOWN`. Validation failures return `400` with a typed code. A
route payload carrying `toolPack` is rejected before persistence; the tool pack
always comes from the role definition.

The handoff replay contract is prepared but has no API or runtime in S1. A
runtime must validate `factory.handoff.v1`, then look up
`(campaignId, idempotencyKey)` before expiry/lease/state checks, return the
previous receipt with `replayed=true` on a matching canonical digest, and reject
a different digest under the same key. `agent_handoffs` enforces the unique
`(campaign_id, idempotency_key)`; `risk`/`assurance` are Core echoes. REPLAN is
a Core-started transition that creates a Planner handoff; Core never authors a
WorkGraph and no plan is accepted without a Planner receipt.

## DTOs for Office

`native/src/agent_roles.rs` derives `ts_rs::TS` for every public DTO. The
generated surface is `office/src/generated/agentRoles.ts`, produced by:

```sh
cargo test -p factory-native --lib export_agent_role_bindings
scripts/ci/check-agent-roles-generated.sh
```

Office must render the role matrix, effective/default values, capability,
blockers, revisions and audit from these DTOs. No field is write-only except the
existing provider credential, which remains outside this API.

## Interface for the next lanes

S2/S2.5/S3–S5 runtime work must:

1. Resolve the exact role view and revision at scheduling time.
2. Refuse to dispatch when `executable` is false; surface the blocker.
3. Freeze the exact role route revision into the call/session/handoff record.
4. Use only the declared fallback when global `fallbackMode` permits it and the
   route is executable; never substitute silently.
5. Honor `effectiveRoute` and `fieldSources`, including `effectiveMaxConcurrency`
   and the global policy; Core remains the scheduler.
6. Keep the deterministic no-progress breaker as the hard stop; Supervisor
   proposals do not override it.
7. Record the effective provider/model/role identity in telemetry and the
   inference ledger.
8. Use `admit_handoff` for replay/idempotency, including the handoff TTL.
9. Treat `risk`/`assurance` as Core echoes, never model-selected values.
10. On REPLAN, create a Planner handoff; never author a WorkGraph in Core.
11. In `PROPOSAL_ONLY`, wait for the Owner; the Lead never applies a Supervisor
    proposal.

Not implemented by S1: agent sessions, handoffs, Lead state machine, runtime
scheduler, Supervisor runtime, reviewer fleet execution, Office role matrix.
The database and typed API are ready for those lanes.

## Verification

- `cargo fmt --all -- --check`
- `cargo check --locked`
- `cargo clippy --all-targets --features test-support --locked -- -D warnings`
- `cargo test --lib agent_roles`
- `cargo test --lib agent_handoff`
- `cargo test --lib db::agent_roles`
- `cargo test --features test-support --bin factory-core agent_role`
- `scripts/ci/check-agent-roles-generated.sh`

These are implementer self-tests against the branch candidate. They are not
independent verification, Quality Gate acceptance, a live provider test or a
browser acceptance result.
