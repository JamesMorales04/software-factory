# Agent-per-role Core foundation (S1)

**Status:** implemented Core/DB/API/type foundation, implementer self-test only.
No runtime agent session, handoff, Lead state machine or Office matrix is
implemented by this slice. Nothing here grants authority, budget, tools,
authorization, candidate acceptance or delivery.

**Base:** `eae7431a` (branch `factory/agent-roles-core-20261125`).
**Migration:** `migrations/0089_agent_roles.sql`,
`migrations/0090_agent_capability_probe_integrity.sql`,
`migrations/0091_agent_capability_probe_authorization_guards.sql`,
`migrations/0092_agent_capability_probe_watermark.sql`,
`migrations/0093_agent_capability_probe_watermark_timestamp.sql`.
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
  visibility (`SEEDED_DEFAULT`, `DEFAULT`, `POLICY_CEILING`,
  `MODEL_CAPABILITY`, `ROLE_DEFINITION`).
- The `supervisor` agent role does not rename the `factory-supervisor` service.
- Role definitions are immutable at the database layer, not only through the
  API.
- Capability verification is written only by a bounded Core-owned probe; all
  seeded capability rows start declared and unverified. Probe evidence is
  append-only, single-flight per provider/model, applied monotonically by
  `completed_at`, and recorded with a diagnostic authorization plus usage/cost.
- Fallback routes require declared, verified capability and enough token
  capacity; otherwise the role is not executable.
- The DTO drift check is wired into the native Rust workflow and the quality
  harness; both regenerate and run `git diff --exit-code`.
- No model/tool stall guard is implemented in S1. The only non-streaming bound
  is the explicit diagnostic probe timeout; runtime calls must use
  streaming-aware liveness later.
- `currentUpdatedAt` identifies the effective revision; editing the default
  revision does not change it.
- Handoff replay also verifies the receipt's campaign and idempotency key, not
  only its digest.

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
a role is a data migration: insert the definition, a first `SEEDED_DEFAULT` route
revision and a head row. Runtime behaviour derives from the row's capabilities
and tool pack. Definitions are protected by immutable DB triggers.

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
| `agent_model_capabilities` | Core-declared `(provider, model)` capability facts plus separate probe verification (`verified_at`, `verification_source`, `evidence_ref`). No seed is verified. |
| `agent_capability_probes` | Append-only bounded probe evidence: status, structured/tool checks, request/response digests, calls, token/cost usage, applied flag, sanitized detail, actor and timestamps. |
| `agent_capability_probe_authorizations` | Bounded diagnostic authorization per probe: provider/model, actor, max calls/tokens/cost, issue/expiry, consumed usage and evidence reference. |
| `agent_capability_probe_leases` | Per-`(provider, model)` single-flight lease with expiry. |
| `agent_role_route_revisions` | Immutable revision per role with all effective route values and `source` (`SEEDED_DEFAULT`/`DEFAULT`/`EXPLICIT`). Tool packs are code-owned and never caller-selected. |
| `agent_role_route_heads` | Current effective revision, explicit default revision, source and update time. A reset repoints the head to the default revision and preserves its source. |
| `agent_runtime_policy_revisions` | Immutable global runtime policy revisions, including the handoff TTL. |
| `agent_supervisor_policy_revisions` | Immutable Supervisor policy revisions. |
| `agent_policy_heads` | Current/default revision for `runtime` and `supervisor`. |
| `agent_handoffs` | Prepared replay identity table. S1 writes no handoff; the unique `(campaign_id, idempotency_key)` and canonical digest contract are ready for the runtime lanes. |
| `agent_config_audit` | Append-only audit of role/policy changes. |

Revisions, definitions and audit are protected by SQLite triggers; a direct
`UPDATE`/`DELETE` on a definition, revision or audit row aborts. No credential or
secret enters these tables.

### Explicit defaults

Every role has a seeded `SEEDED_DEFAULT` revision and every policy has a seeded
default revision. The defaults are data, visible through the API and editable
through dedicated default endpoints. An Owner-edited default revision is
`DEFAULT`; the original seed remains `SEEDED_DEFAULT`. There are no hidden
constants for provider, model, base URL, limits, retries, fallback, concurrency
or trigger values.

Seeded role defaults are deliberately disabled and unconfigured
(`enabled = false`, empty provider/model/base URL, `maxInputTokens = 90000`,
`maxOutputTokens = 32768`, timeout 300 s, retries 2, fallback `FAIL_CLOSED`).
Core does not assume a provider, model or credential. Editing a default is
audited; resetting an override returns exactly the current default revision and
preserves whether it is seeded or Owner-edited.

The runtime policy seeds exactly: implementer concurrency 1, reviewer
concurrency 4, timeout 300 s, retries 2, handoff TTL 900 s, no-progress
observation 70%, fallback `FAIL_CLOSED`. The Supervisor policy seeds disabled,
stage transition and reviewer-blocked triggers on, failed-attempts threshold 3,
repair threshold 2, no-progress 80%, max interventions 3, `PROPOSAL_ONLY`,
cooldown 300 s and owner escalation on. The exact values are returned with
`source = SEEDED_DEFAULT`.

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
  override, an Owner-edited default or a seeded default;
- `fieldSources` — per-field provenance (`EXPLICIT`, `DEFAULT`,
  `SEEDED_DEFAULT`, `POLICY_CEILING`, `MODEL_CAPABILITY`, `ROLE_DEFINITION`);
  no derived or tightened value is hidden;
- `revision`, `currentUpdatedAt`, `defaultRevision`, `defaultUpdatedAt`;
- resolved `capabilities` with declared and verified facts, verification state
  and last probe identity;
- `executable` plus typed `blockers`;
- `effectiveMaxConcurrency` and `concurrencyLimitSource`.

A stored route is never rewritten on read. If a provider is later disabled or a
credential removed, the route becomes non-executable with explicit blockers.
Token limits and concurrency use `strictest wins`: the visible `effectiveRoute`
is capped by the declared model limit or global policy ceiling, and
`fieldSources` names the stricter source. `declaredMaxContextTokens` is the total
context budget: `maxInputTokens + maxOutputTokens` must fit it. The seed uses
90,000 input + 32,768 output for a 128,000-token model.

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
- input/output bounds above the declared model capability, including
  `maxInputTokens + maxOutputTokens` above the total context;
- zero/out-of-range limits, timeout, retries or concurrency;
- a malformed/non-HTTPS base URL (loopback HTTP is allowed);
- `FAIL_CLOSED` with a fallback route, or `DECLARED_ROUTE` without one;
- a fallback identical to the primary route;
- a declared fallback when the global runtime policy is `FAIL_CLOSED` (checked
  before the primary-route early return);
- an unavailable fallback provider/model/capability, unverified fallback
  capability, missing credential or insufficient fallback token capacity.

Reads evaluate current provider facts and return `blockers` rather than silently
choosing another route. Typed API error codes include
`AGENT_ROLE_UNKNOWN`, `AGENT_ROLE_INVALID`,
`AGENT_MODEL_CAPABILITY_UNSUPPORTED`, `AGENT_MODEL_CAPABILITY_UNKNOWN`,
`AGENT_PROVIDER_NOT_CONFIGURED`, `AGENT_PROVIDER_DISABLED`,
`AGENT_FALLBACK_NOT_PERMITTED`, `AGENT_FALLBACK_INVALID`,
`ROLE_CAPABILITY_UNVERIFIED` and
`AGENT_SUPERVISOR_ROUTE_NOT_EXECUTABLE`.

Capability verification is separate from declaration. **No seeded row is
verified.** A row may declare structured output/tool calls and still be
non-executable until a real Core-owned probe writes a non-empty `verified_at`,
`verification_source` and `evidence_ref`. The target
`opencode-go/deepseek-v4.1-flash` fails closed with
`ROLE_CAPABILITY_UNVERIFIED` before its Owner-run probe. Historical evidence is
provenance only and is not cited as live verification.

The probe (`POST /agent-roles/model-capabilities/probe`) is a bounded
Owner action:

- requires an enabled, configured provider with a decryptable stored credential;
- requires a declared capability row for the exact `(provider, model)`;
- supports OpenAI-compatible chat-completions transports only;
- issues a diagnostic authorization with two calls, 8,192 input and 512 output
  tokens, a computed cost ceiling, 300 s expiry and the authenticated actor;
- holds a per-`(provider, model)` lease; a concurrent probe returns
  `429 AGENT_CAPABILITY_PROBE_IN_FLIGHT`;
- performs one structured-output call and one forced tool-call probe, with no
  retry;
- records `usage` tokens and computed cost in the append-only
  `agent_capability_probes` evidence and consumes the authorization;
- requires `usageKnown` for application; missing usage, expiry, exceeding
  calls/tokens/cost or an older `completed_at` persists evidence with
  `applied=false` and leaves the effective verification unchanged;
- derives `verificationState` from the latest **applied** probe, while
  `lastProbeId`/`lastProbeAt` may still name the latest evidence row; a FAILED
  applied probe wins over stale success flags and makes the role non-executable;
- sets verified flags and `evidence_ref = capability-probe:<id>` only from the
  observed, applied result; a FAILED applied probe clears prior verification;
- keeps probe evidence indefinitely (no deletion path) and exposes only the
  latest 100 rows.

S1 enforces single-flight, not a cooldown or quota. Sequential repetition is an
explicit Owner action and every repetition is durable evidence; a future
rate/abuse policy may add a cooldown without weakening single-flight.

Authorization identity, bounds, state and consumed usage are guarded:
authorizations are not deletable, terminal states cannot regress to `ISSUED`,
and calls/tokens/cost/evidence cannot be mutated after consumption. The
authenticated `actor` must match the lease and the authorization before an
outcome is consumed, and lease release is actor-bound. Legacy `verified_*` rows without an `applied=1` probe whose
`capability-probe:<id>` matches `verification_applied_at` read as `UNVERIFIED`,
are cleared by `0091`, and `0092` preserves the maximum applied-probe
`completed_at` (including FAILED) so an older backlog probe cannot reactivate
them.

Migrations `0090`–`0093` add the authorization, lease, usage/applied fields,
append-only probe and authorization guards, and the status/flag/digest checks.
`0091` clears any legacy `verified_*` flags that are not backed by an
`applied=1` probe whose `capability-probe:<id>` evidence matches
`verification_applied_at`. `0092` preserves the applied watermark as
`MAX(completed_at)` over every applied probe, including FAILED. `0093` requires
the matching applied probe's `completed_at` to equal `verification_applied_at`,
so a matching evidence reference with a different timestamp is cleared and
re-watermarked. Legacy evidence is provenance, never verification.
A database that applied the pre-288d0128 rewritten `0089` must be recreated
because its checksum is no longer the committed one. A database on the
`288d0128`/`b680771b` path uses `0091`–`0093` and does not need a recreate. No
production or retained database has been claimed.

The probe response returns the issued `authorization` envelope and the probe
receipt. The `AgentCapabilityProbeView` is the authoritative receipt: it carries
`authorizationId`, `calls`, input/output tokens, cost, `usageKnown` and
`applied`. The authorization's terminal state and consumed usage are persisted
in `agent_capability_probe_authorizations`; no separate response contract is
claimed for them.

The real credentialed probe against OpenCode Go is **NOT_TESTED** until the
Owner executes it. The test suite proves the path with a local fake upstream and
proves the unverified state before any probe.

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

No `model_stall_guard_secs` or `tool_stall_guard_secs` is implemented in S1.
The only non-streaming bound is the explicit diagnostic probe timeout, which is
an Owner action rather than a runtime model-call deadline. The probe test with a
delayed non-streaming response proves it is not failed by an arbitrary short
stall guard. Runtime calls must later use streaming/heartbeat-aware liveness,
process/transport liveness and explicit cancellation, never a total deadline on
a progressing non-streaming call.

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
| GET | `/agent-roles/model-capabilities` | Declared/verified model capabilities with verification state and last probe. |
| POST | `/agent-roles/model-capabilities/probe` | Run the bounded Owner capability probe; body `{provider, model}`. |
| GET | `/agent-roles/model-capabilities/probes` | Last 100 probe evidence rows. |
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
previous receipt with `replayed=true` only when the receipt's campaign,
idempotency key and canonical digest all match the envelope, and reject a
different digest or a crossed receipt under the same lookup. `agent_handoffs`
enforces the unique `(campaign_id, idempotency_key)`; `risk`/`assurance` are Core
echoes. REPLAN is a Core-started transition that creates a Planner handoff; Core
never authors a WorkGraph and no plan is accepted without a Planner receipt.

## DTOs for Office

`native/src/agent_roles.rs` derives `ts_rs::TS` for every public DTO. The
generated surface is `office/src/generated/agentRoles.ts`, produced by:

```sh
cargo test -p factory-native --lib export_agent_role_bindings
scripts/ci/check-agent-roles-generated.sh
```

Drift is gated in `.github/workflows/native-rust.yml`, in
`scripts/ci/quality-harness.sh` when Cargo or the development image is
available. Both fail on a mutated generated copy because they regenerate the
Rust-derived file and run `git diff --exit-code`; the quality harness exits 2
when the check cannot run and no explicit skip was requested.

Office must render the role matrix, effective/default values, capability,
verification state, last probe, blockers, revisions, `currentUpdatedAt` and
audit from these DTOs. `AgentCapabilityProbeView` exposes the sanitized probe
evidence. No field is write-only except the existing provider credential, which
remains outside this API.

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

**S2 runtime foundation (internal-only, separate branch):** the handoff
contract/ledger, pure Lead routing state machine, independent Triage/Planner/Spec
Manager/Supervisor runners, effective-route checks, role usage and supervision
records now exist in `native/src/agent_handoff.rs`, `native/src/agent_runtime/`
and `native/src/db/agent_runtime.rs`; migrations 0094–0095 add the durable
tables and the `AGENT` model-call ledger role. They are not wired into a
production Campaign, have no Office/API surface and do not retire the old path.
See [agent roles S2 runtime](agent-roles-s2-runtime.md).

## Verification

- `cargo fmt --all -- --check`
- `cargo check --locked`
- `cargo clippy --all-targets --features test-support --locked -- -D warnings`
- `cargo test --lib agent_roles`
- `cargo test --lib agent_capability_probe`
- `cargo test --lib agent_handoff`
- `cargo test --lib db::agent_roles`
- `cargo test --test migration_agent_roles_legacy`
- `cargo test --features test-support --bin factory-core agent_role`
- `cargo test --features test-support --bin factory-core agent_capability_probe`
- `scripts/ci/check-agent-roles-generated.sh`

These are implementer self-tests against the branch candidate. They are not
independent verification, Quality Gate acceptance, a live provider test or a
browser acceptance result. The real credentialed capability probe against
OpenCode Go remains `NOT_TESTED` until the Owner runs
`POST /agent-roles/model-capabilities/probe` with the target provider/model.
