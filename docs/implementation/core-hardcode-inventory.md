# Core hardcode and coupling inventory (W0 baseline)

**Status:** W0 inventory complete; baseline only, no fixes. Source: read-only
`explore` audit on 2026-12-22 plus orchestrator review.
**Use with:** [core-engineering skill](../../.agents/skills/core-engineering/SKILL.md),
[ADR-0051](../architecture/decisions/ADR-0051-core-configurable-kernel.md),
[tracker](core-program-tracker.md).

Line numbers are approximate and move as waves land. Tests/fixtures were
separated from production code using `#[cfg(test)]` boundaries where possible.
Any item is owned by the wave shown in the tracker; shared files remain
orchestrator-only.

## 1. Providers, models, routes and funding hardcoded

- `native/src/provider_catalog.rs` — static `CATALOG` with only
  `opencode-go`/`opencode`/`codex`, default models `deepseek-v4.1-flash` and
  `gpt-6-luna`, `OpenCodeGoSibling` discovery special case.
- `native/src/provider_adapter.rs` — only `OpenAiChatCompletions` and
  `CodexAppServer`; `from_kind` closed to `"opencode"|"codex"`.
- `native/src/execution_profile.rs` — `SupportedExecutionRoute`/`SUPPORTED_ROUTES`
  three fixed routes; fixed three `ExecutionRole` fields; legacy V1 types.
- `native/src/lead.rs` — `ProviderRoute::validate` literal three tuples.
- `native/src/execution_policy.rs`, `funding_status.rs`,
  `subscription_admission.rs` — provider-specific funding enums/allowlists,
  `TEST_MODEL_ROUTES` for `opencode-go`.
- `migrations/0022_provider_settings.sql` — `kind CHECK ('opencode','codex')`,
  `auth_mode CHECK`, fixed productivity columns; migrations `0048`/`0058` contain
  `model_name = 'gpt-6-luna'` checks; `0089` seeds model capabilities.
- `native/src/bin/core.rs` — default `FACTORY_MODEL_PROVIDER=opencode-go`,
  `FACTORY_MODEL_NAME=deepseek-v4.1-flash`; provider-specific canonical URL,
  extra usage, subscription admission/test transport, repair/autonomy gates;
  `SUPPORTED_ROUTES` projection.
- `native/src/intake.rs` — `autonomous_subscription_profile` requires
  `opencode-go` both Lead and Implementer; fixed R0 policy terms.
- `native/src/bin/worker.rs`, `runtime_broker.rs`, `provider_session.rs` —
  provider-kind string matches; fixture remains a test seam.
- Office: `Home.tsx` `profileRunsAutopilot` checks `opencode-go`;
  `ExecutionProfiles.tsx` defaults `opencode-go`; `ProviderFundingStatus.tsx`,
  `RequestWorkspace.tsx`, `AgentOffice.tsx`, i18n literals.

**Target:** provider/connection registry + adapter metadata; config-driven
routes/models/funding; provider names only in defaults/fixtures. **Wave W1.**

## 2. Closed enums that should be project/profile data

- `native/src/lead.rs` — `Capability` (4), `QualityProfile`
  (NodeBasic/NodeBrowser/Generic), `CheckKind` (7), fixed
  `required_check_kinds`; `ProjectConfig` typed closed.
- `native/src/execution_profile.rs` — fixed three roles/category; remove legacy
  V1/V2 types.
- `native/src/db/model_calls.rs` — `ModelCallRole` enum; needs extensible
  role/purpose representation.
- `native/src/planning/mod.rs` / `route.rs` — fixed `ReviewerRole` 6 roles,
  fixed `ReviewerPlan::for_lane`, fixed planning artifacts/OpenSpec by lane.
- `native/src/agentic.rs` — closed request/route/assurance/assertion kinds;
  literal stack detection lists; fixed context policy defaults.
- `native/src/agent_roles.rs` — seeded role slugs/packs/classes and match-based
  validation; `migrations/0089`, `0107`, `0108` closed CHECK constraints.
- `native/src/planning/stack.rs` — preset stack options/capabilities and fixed
  ADR/docs paths, Rust-only dependency plan.
- `native/src/planning/docs.rs` / `dod.rs` — fixed baseline docs paths,
  `AGENTS.md` check, fixed command keys; `route.rs` fixed artifacts.
- `native/src/planning/skills/catalog.rs` — built-in ~60 technology packs,
  fixed review days/blocking.
- `native/src/tool_gateway.rs`, `context7.rs` — closed gateway roles and example
  MCP servers/endpoints.

**Target:** data tokens/registries/config for capabilities, quality profile,
check kinds/tags, docs baseline, lanes/artifacts, tools/roles; presets optional.
**Wave W2 (policy/verification), W3 (tools), W6 (planning/workflow).**

## 3. Productivity caps and fixed timeouts to remove or reclassify

**W6 status:** resolved. Fixed productivity caps in `lead.rs`, `agentic.rs`,
`planning/mod.rs`, `autonomy.rs`, `execution_policy.rs` and `core.rs` were
replaced by high configurable technical representation ceilings; budgets are
nullable optional (`null` = unlimited) and visible; no-progress now uses
evidence-delta thresholds/actions with no wall-clock timeout; docs/DoD/OpenSpec
and platform selection are project/runtime policy driven. See tracker W6 notes
and `docs/contracts/local-config.md`.

- `native/src/lead.rs` — `MAX_WORK_UNITS=8`, `MAX_PREDECESSORS=8`,
  `MAX_GRAPH_TASKS=32`, `MAX_CHECK_TIMEOUT_SECS=600`, other unit/spec caps,
  `SpecBudget` mandatory defaults, legacy budgets.
- `native/src/agentic.rs` — `MAX_WORK_UNITS=24`, `MAX_UNIT_PATHS=32`,
  `MAX_SPEC_REQUIREMENTS=40`, `MAX_SPEC_CASES=12` (inconsistent with `lead.rs`).
- `native/src/bin/core.rs` — `AGENTIC_PLAN_MAX_ATTEMPTS=3`, schema max units,
  max requirements/cases, prompts “attempt X of 3”.
- `native/src/planning/mod.rs` — fixed list/length caps, `LARGE_OBJECTIVE_CHARS`,
  `R0_AUTONOMY_POINTS`, `expected_units > 24`.
- `native/src/autonomy.rs` (`MAX_REPAIR_POINTS`), `execution_policy.rs`
  (`AutonomyPolicy` R0..R3, `OperationLimits` NonZero fields, `ProgressPolicy`
  observation timeout), `autonomy_charter.rs` (mandatory budgets >0).
- `native/src/intake.rs` — 30-day policy validity, max parallel 1, fixed R0.
- `native/src/agent_roles.rs` / migrations `0108` — token/time/retry/cooldown
  and tool-grant replan/attempt limits; classify safety vs optional policy.
- Smaller caps/timeouts to review/configure: `model_routing.rs`,
  `model_gateway.rs`, `provider_reliability.rs`, `planning/environment.rs`,
  `environment_builder/policy.rs`, `dependency_*`, `review.rs`,
  `semantic_review.rs`, `verification_contract.rs`, `openspec.rs`,
  `delivery.rs`, `quality.rs`, `db/mod.rs` page max, `db/stage_telemetry.rs`,
  `agent_capability_probe.rs`, `worker.rs`, `supervisor.rs`,
  `runtime_broker.rs`.

**Target:** no Core productivity caps; budgets nullable/visible; technical safety
ceilings high/configurable; evidence-delta no-progress configurable/disableable.
**Wave W6 — addressed (see W6 status above).**

## 4. Technology and ecosystem coupling

- ~~Cargo-only dependency broker/service/acquire: `dependency_broker.rs`,
  `dependency_service.rs`, `bin/dependency_acquire.rs`, `dependencies.rs`
  (crates.io only), `core.rs` literal `Cargo.lock`, stack dependency plan only
  for Rust.~~ **W4 resolved:** shared data-driven `manifest_adapters` registry,
  generic Nix-first `DependencyPlan`, adapter-driven broker/evidence and
  multi-ecosystem runtime defaults; see
  `docs/contracts/dependencies-knowledge.md`.
- ~~Knowledge/explorer only Cargo/package.json: `knowledge.rs`,
  `core.rs::explorer_inventory`.~~ **W4 resolved:** shared committed-tree
  inventory with nested/workspace manifests, adapters, provenance, duplicate
  counts and pinned/range semantics, wired to `ProjectDiscovery` and Core
  explorer/knowledge endpoints.
- ~~Fixed `x86_64-linux`: `planning/environment.rs` `DEFAULT_PLATFORM`/pin/Nix
  template, `environment_builder/{policy,request,metadata,nix,closure}.rs`,
  `runtime_broker.rs`, `core.rs` Nix versions.~~ **W6 resolved:** target Nix
  platform selection from runtime/project config bound through plan/spec/
  build/check metadata; default remains `x86_64-linux`. Host Windows is W9.
- ~~Fixed docs/methodology: `core.rs::project_has_engineering_docs`,
  `planning/docs.rs`, `dod.rs`, `route.rs`.~~ **W6 resolved:** project
  `documentationBaseline`, `QualityPolicy`-driven DoD, validated planning
  policy (OpenSpec optional, no AGENTS/ADR mandate).
- Hard exclusions by substring `secret`/`credential`/`password`:
  `project_policy.rs` false-positive risk; refine exact components + audited
  exception. **W2**.
- Global license policy: `planning/license_policy.rs` include_str catalog/profile,
  `planning/environment.rs` global hash/revision, `environment_builder/policy.rs`,
  reserved `environment_license_overrides` table with no writer. **W2**.
- Stack/manifest normalization lists in `planning/environment.rs` and
  `project_import.rs`. **W2/W4**.

## 5. Autonomy and risk coupling

- Fixed R0: `intake.rs`, migrations `0004`/`0033`/`0034` CHECKs, `core.rs`
  autonomy/grant checks and risk mapping.
- `opencode-go` subscription profile/admission in `intake.rs`, `core.rs`, Office
  `Home.tsx`.
- `PROJECT_SCOPE_REQUIRED` in `db/intake.rs` requiring non-empty allowed paths
  and capabilities; `core.rs::configure_project` derives fixed
  capabilities/quality profile.
- Global `RESERVED_MATTERS`, charter defaults (`max_tool_installs: 10`), global
  `policy_autonomy=0` in `0059`, fixed autonomy gates/points.
- Current `ProgressPolicy` includes observation timeout and fixed thresholds;
  must move to evidence-delta no-progress.

**Target:** single AUTONOMOUS mode; policy draft→auto grant or exception;
risk/budgets from project charter/config (`null` unlimited visible); no provider
coupling. **Wave W1/W2/W6.**

## 6. Authentication and access (local single-user vs Tailscale)

**Remove for local single-user (W1/W7):**
- `native/src/bin/core.rs`: operator/device auth fields, enrollment file/status,
  bootstrap/recovery commands/codes, `/auth/bootstrap|session|logout|logout-all|rotate`,
  session/CSRF middleware, device-pairing merge; Office auth gate.
- `native/src/device_session.rs`, `device_pairing.rs` (keep/replace minimal
  non-auth access/tailscale status if needed), `db/device_sessions.rs`,
  `db/device_pairing.rs`, `db/access_revocation.rs`; migrations `0024`, `0025`,
  `0049`; tests `device_pairing_code_tests.rs`, auth tests.
- `factory` launcher `issue-bootstrap-code`/`issue-recovery-code`; compose
  scripts/UAT enrollment; Office `App.tsx`, `coreApi.ts` auth/CSRF/device types,
  `AccessDevices.tsx`, `DevicePairClaim.tsx`, i18n `access.*`/`pair.*`/`app.enroll*`.
- Keep internal service tokens generated/managed by stack/config
  (`compose_init.rs`), not Owner-visible.

**Preserve for Tailscale (ADR-0027):**
- `compose.tailscale.yaml`, `deploy/tailscale/serve.json` (Serve HTTPS through
  isolated Unix socket, `AllowFunnel:false`, no host port, exact
  `FACTORY_TRUSTED_ORIGINS`), `core.rs` isolated listener/origin checks,
  Tailscale status projection (non-auth).
- Config portable fields `access.tailscale`; no Factory login/enrollment for
  Tailscale; do not trust Tailscale identity headers.

## 7. Mutable EnvironmentSpec / install_tool gap

**W5 resolved:** `EnvironmentSpec` stays immutable as the base, while
`environment_heads` is a mutable CAS pointer per Action/Campaign scope to
append-only `environment_revisions` (migration `0119`). Bounded `install_tool`
runs automatically through Core `POST /worker/install_tool`, the Worker tool
catalog/packs/prompts/schemas, the digest-pinned runtime broker and builder
install operation within policy/license/budget controls, without pausing or
restarting the attempt. Check/verifier/candidate/Gate receipts carry the exact
revision; old evidence is stale and checks rerun against the active revision
before final/Gate. Explicit rollback is audited. Real Nix/Podman install and
browser revision states remain `NOT_TESTED`.

## 8. Portable configuration: export vs state

**W7 resolved:** `PortableConfig` exports/imports runtime
(`factory_settings.runtime_config_json`, environment builder
image/digest/platforms), access/Tailscale (`access_config_json`), provider
settings/metadata/clear local secrets, execution profiles/revisions/default,
agent role routes, tool acquisition policy/catalog/MCP definitions
(`mcp_server_configs`), project definitions/configs/charters, GitHub connection
config/token. Secrets are clear local single-owner values in the ignored
`factory.local.json` (`0600`); no master key/encryption layer exists.
Internal service tokens stay compose-init managed and are not exported.

**Never export (work state/audit/derived):** campaigns/runs/attempts/leases/
receipts/sessions/candidates/gate decisions/events/idempotency, lead requests/
assessments/frozen plans/authorizations, provider sessions/tool events/turn
reservations/egress, model call/inference ledger, funding admission/policy
history, progress/check receipts, autonomy repairs, workflow runs/outbox/
external effects, environment plans/specs/receipts/identity facts, tool gateway
calls, agent runtime state/handoffs/work units/graphs/specs, issue intake
batches/items, GitHub sync caches, telemetry/audit logs, project sync/derived
discovery caches, workspaces/containers/volumes. Explicit W7 tests assert work
tables are absent/unchanged and invalid/active-work import applies nothing.

**Wave W7 — addressed (see tracker W7 notes).** Acceptance: export excludes
work-state tables; import on fresh volume restores every config section;
atomic rejection on invalid/partial file or active work; env > config >
defaults precedence; Tailscale fields validation/round-trip and overlay
policy.

## 9. Shared files and ownership risks

- Orchestrator-only: `native/src/bin/core.rs`, `native/src/db/mod.rs`,
  `migrations/*`, `factory.example.json`, `AGENTS.md`, ADR/contracts/README,
  parity/capabilities/tracker, share docs and scripts. Extract modules rather
  than parallel edits.
- High-conflict files: `core.rs` (touched by all waves), Office
  `coreApi.ts`/i18n catalogs, `worker.rs`/`supervisor.rs`,
  `planning/environment.rs`/`environment_builder/**`/`runtime_broker.rs`,
  `lead.rs`/`planning/mod.rs`/`agentic.rs`/`agent_roles.rs` (tests co-located),
  `db/tests.rs`, fixtures/UAT scripts with provider literals.
- Wave ownership suggestions are recorded in the subagent briefs and tracker;
  one owner per hot file per wave, sequential integration by orchestrator.

## Risks / open decisions carried forward

1. Legacy V1/V2 profile/policy decoders and historical evidence: default remove;
   escalate if a real historical-evidence requirement appears.
2. ~~Master-key removal/migration of encrypted DB credentials; tokens internal
   to stack vs portable config.~~ **W7 resolved:** migration 0121 removes
   ciphertext/nonce columns; local secrets are clear single-owner values;
   internal compose tokens remain generated/not Owner-visible.
3. Tailscale exact-origin/CSRF/host checks preserved without Factory login;
   `access.status` non-auth telemetry.
4. Precise config-vs-state classification per table; audit append-only tables
   excluded.
5. License policy precedence global/profile/project + spec hash/evidence.
6. EnvironmentHead unit/ownership/concurrency/rollback/stale-check semantics.
7. Safety ceilings vs no productivity caps; `ProgressPolicy` replacement.
8. Risk/autonomy one-mode + grant/exception details.
9. Provider registry adapter scope (OpenAI-compatible/Codex/native) and funding
   metadata.
10. Dependency strategy adapters/evidence without Cargo producer.
11. Removing docs/AGENTS/OpenSpec assumptions from Core and updating fixtures/
    prompts/tests.
12. Mass fixture/UAT literal update surface under no-legacy policy.
13. Storage/retention/pagination and large artifact separation.
14. Shared-file contention; orchestrator integration required.
