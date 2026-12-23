# Core program tracker

Living ledger for the Core-first refactor and the deferred roles/agents work.
Updated by the orchestrator after every wave or subagent delivery. No row is
`MERGED` without candidate-bound evidence and green CI; anything not exercised
is recorded as `NOT_TESTED` or `BLOCKED`.

## Current status

- Program owner/orchestrator: main session
- Current wave: W0–W9 complete — Core deterministic configurable kernel, portable local config, Lead/Planner review, autonomy exceptions, fixture evals/traces and Windows launcher/path-policy/doctor surface
- Current branch: `main` (W5/W6/W7/W9/W8 stacked PRs merged through green CI; residual real-host verification recorded below)
- Last update: W0–W9 delivered; W5–W9 merged via PR #122/#123/#124/#125/#126; real Windows host, live provider/real-agent eval, real host Tailscale Serve and real Compose/Nix execution remain BLOCKED/NOT_TESTED.
- Legacy compatibility: explicitly not required
- Priority: functional product first; non-blocking security hardening deferred

## Waves

| Wave | Scope | Status | Branch/PR | Config fields | Evidence / residual |
|---|---|---|---|---|---|
| W0 | ADR-0051, local-config contract, tracker, `core-engineering` skill, hardcode inventory, migration reservations | MERGED (PR #117) | `main` | skeleton | 6/6 CI checks passed |
| W1 | Provider/route/role registry, local/Tailscale access simplification, single autonomous mode + minimal grant/exception | MERGED (PR #118) | `main` | providers, executionProfiles, access, tailscale, exceptions | 6/6 CI checks green on `713558e8`; includes pricing baseline, automatic semantic triage, METERED provider turns and environment telemetry fixes; full intake-full browser journey PASS locally |
| W2 | Project policy/verification taxonomy: capabilities, quality profile, check kinds/tags, license policy, allow-all scope, risk/charter | MERGED (PR #119) | `main` | projects policy fields | 6/6 CI checks green on `0da3a512`; Core bin 172/172; license policy 8, environment 54, environment_builder 81, license decision 21+7; Office 591 + typecheck/lint/typed/knip/build; Python 306; xtask 71+2; migrate 0116; parity/architecture/hygiene PASS; intake-full PASS |
| W3 | Tool registry/packs + read sandbox: read/list/grep, delete/rename/patch, no mandatory write_file for read-only | MERGED (PR #120) | `main` | tools | 6/6 CI checks green on `b0a4e40a`; registry/packs/sandbox tests and local intake-full PASS |
| W4 | Dependencies + knowledge agnostic: strategy adapters, Nix-first/generic, no Cargo-only, multi-manifest inventory | MERGED (PR #121) | `main` | projects[].dependencies | 6/6 CI checks green on `cb41825e`; adapter-driven dependency/knowledge tests and migrations 0117/0118 PASS |
| W5 | Environment mutable head + revisions, automatic `install_tool`, stale-check revalidation | MERGED (PR #122) | `main` | environment.dynamicTools | 6/6 CI checks green on `41b7858b`; migration `0119`; merged at `0bed1372`; real Nix/Podman install and live browser acceptance NOT_TESTED |
| W6 | Planning/docs/workflow flexible, no productivity caps, optional visible budgets, no-progress by evidence delta, storage retention/pagination, platform targets | MERGED (PR #123) | `main` | runtime.storage/progress/environmentBuilder, projects.documentationBaseline/platforms/planning, optional budgets | 6/6 CI checks green on `94c78a2b`; migration `0120`; merged at `04cff491`; real Nix/Podman stack and live provider NOT_TESTED |
| W7 | Portable `factory.local.json` export/import/validate + `factory.example.json` + Tailscale configuration | MERGED (PR #124) | `main` | full config schema | 6/6 CI checks green on `977587c5`; migration `0121`; live host Tailscale device verification NOT_TESTED; see W7 notes/delivery log |
| W8 | Lead chat + Planner plan-consistency review, exceptions UI/enforcement, full browser journey, config restore E2E, eval/traces | MERGED (PR #126) | `main` | none (config schema unchanged) | 6/6 CI checks green on `10c6fcde`; migration `0122`; real fixture browser journeys and config restore E2E PASS; live provider/real-agent/host Tailscale/Windows NOT_TESTED |
| W9 | Windows real launcher/WSL2/Podman Machine/path policy/doctor/evidence | MERGED (PR #125) | `main` | windows/runtime (CLI/launcher, no schema) | 6/6 CI checks green on `ed33ad50`; launcher/path-policy/doctor deterministic tests PASS; real Windows host verification BLOCKED/NOT_TESTED |

## Migration reservations

| Wave | Reserved migration(s) | Purpose |
|---|---|---|
| W1 | `0115_provider_registry_and_autonomy_exceptions.sql` | Provider connections/adapters, provider-agnostic receipts, autonomy exceptions, METERED campaign mode, retired auth tables |
| W2 | `0116_project_policy_config.sql` | Project policy/quality/check/license config tokens/tables |
| W3 | `0117_tool_registry.sql` | Tool registry/packs if persisted |
| W4 | `0118_dependency_knowledge_config.sql` | Project dependency adapter/knowledge policy configuration |
| W5 | `0119_environment_revisions.sql` | Mutable environment head + revisions/activation |
| W6 | `0120_core_runtime_storage_progress_platforms.sql` | Runtime config/storage/progress settings, project docs baseline/platforms/planning policy, nullable tool-grant budgets |
| W7 | `0121_config_state_cleanup.sql` | Local single-owner secret columns (no master key/ciphertext), access config/MCP server config persistence, config import bookkeeping, retired auth cleanup |
| W8 | `0122_core_w8_reviews_and_evals.sql` | Append-only Planner plan-consistency reviews and deterministic multi-stack fixture evaluation run reports |

| W9 | — (none) | Launcher, path policy and doctor are host CLI code; no schema change |
Numbers are reserved by the orchestrator. No subagent may create a migration
without confirmation; destructive/clean schema changes are acceptable because
legacy compatibility is not required.

## Deferred roles/agents refactor (do not forget)

| Component | Current state | Needed in roles phase | Notes |
|---|---|---|---|
| Plan consistency review | **W8 implemented:** existing `planner` role/route wired for structured objective↔PlanSummary/PLAN review; blocking/failed reviews force explicit Owner plan decision; `NOT_TESTED` explicit for unavailable route | No `PlanCritic` agent | Explicit Owner decision: reuse Planner; live-provider review NOT_TESTED |
| Independent Oracle | `AcceptanceOracle` domain/digest enforcement exists; `IndependentModel` derivation not implemented | Decide Oracle role/route, derivation before dispatch, hidden checks | Not in Core program |
| Role/agent registry consolidation | `ExecutionRole` (3), `agent_roles` seeds, `ModelCallRole` purposes overlap | One data-driven registry/UI/config schema | Minimal registry/routes in W1 only |
| Role skills/tool packs | Seed/catalog exists; not user-configurable per project | Config + UI + exports | Wait for config schema W7 |
| Per-role routing/fallback/cost | Provider catalogue discovery exists; hardcoded assumptions removed in W1 | Role-level fallback policy, pricing, capability probes | Coupled to provider registry |
| Reviewer fleet/specializations | ReviewerRole fixed set + reviewer plans | Configurable reviewers/fleet and independent identity | After Core |
| Session/handoff/supervisor roles | Deterministic context/handoff + Supervisor groundwork | Fresh session rotation, role-level context/handoff policy | Not in Core program |
| Agent evaluation | **W8 first step:** deterministic multi-stack fixture evals compare scaffolding vs baseline with accepted delivery/repairs/interventions/time/tokens/cost, persisted reports and correlated sanitized events/OTLP spans+metrics; no productivity caps | Real live-provider/real-agent and per-role evaluation harnesses remain future work | Fixture-only evidence; live provider/real agent NOT_TESTED |

## Other deferred / watched items

- **Windows real**: W9 implemented the Rust `factory-launcher` (portable
  `windows_launcher` + `path_policy` modules), WSL2/Podman Machine preflight
  (WSL2 distro/kernel, WSL2 backend, rootless, Compose), WSL2 ext4 path policy
  (drive/verbatim/UNC/`/mnt`/OneDrive/profile/HOME/symlink/overlap rejection),
  unified `factory open`/`doctor [--json]`, read-only doctor checks and a thin
  `factory.ps1` wrapper. Deterministic cross-platform tests PASS; **real
  Windows 11/WSL2/Podman Machine host verification remains `BLOCKED`/
  `NOT_TESTED`** (no host available). Target Nix platform config in W6 does not
  equal Windows host support; per-Attempt workspace materialization/cleanup and
  service credentials remain existing/`NOT_IMPLEMENTED`.
- **Workspace/state snapshots**: config file does not restore in-flight work;
  if desired, add separate DB/workspace checkpoint feature (RunState/Session/
  Snapshot split).
- **Evals/traces**: W8 minimal deterministic Cargo/Node/Python/Go/generic
  fixture matrix implemented (`fixture_eval`, Core route, immutable runs,
  correlated sanitized events and OTLP spans/metrics); live provider/real-agent
  evaluation and role-level comparisons remain NOT_TESTED/deferred.
- **Tailscale host evidence**: overlay exists (ADR-0027); after W1/W7 verify
  local-no-login and Tailscale private Serve with exact origin, no Funnel; host
  remote device verification recorded separately.
- **Security/hardening**: SEC-01, extended threat modeling, encryption-at-rest
  master key deliberately deferred; functional core first.
- **Config backup scope (W7/W8 verified):** config only via portable
  `factory.local.json`; no Campaigns/workspaces/receipts/audit/work state.
  Import is atomic and refuses active work or work-state references. W8 real
  E2E exports via `./factory config export` (0600), switches to a fresh
  database, validates/imports, re-probes the restored planner route, proves old
  intake/work events are absent and verifies restored Projects/charter/provider/
  runtime/profile in the Office browser. Agent capability probe evidence is
  re-run on the fresh volume (not a portable secret).

## W8 implementation notes

- **Lead conversation:** existing durable `intake_messages`, follow-up lineage,
  PlanSummary and questions reused. `lead_chat.rs` builds a bounded/redacted
  projection (latest 20 messages/8k chars, answered questions, PlanSummary
  digest/fields; control chars removed, secret-registry + bearer/keyed-pattern
  redaction, explicit omitted counts, canonical context hash) and feeds it as
  untrusted data into Lead assessment, Planner and consistency-review prompts.
  Messages ordered by durable `rowid`. Saving a PlanSummary persists newly
  introduced questions into `lead_questions` without overwriting an existing
  durable answer. Intake summary now projects `parentRequestId`/`sourceMessageId`
  so parent/child links render. Request workspace conversation + follow-up +
  PlanSummary/questions remain real Core-backed controls; no fake Lead replies.
- **Planner consistency review:** new domain `planning::consistency`, strict
  closed JSON Schema/domain validator (`model_output::decode_plan_consistency`),
  bounded prompt `planning::prompts::plan_consistency_prompt`, and migration
  `0122` immutable `plan_consistency_reviews`. `POST/GET
  /agentic/requests/{id}/plan-consistency-review` uses the existing `planner`
  agent-role effective route (capability/route validated; model-call ledger
  purpose `agentic_plan_consistency_review` restricted to the active Planner
  route). Unavailable route records explicit `NOT_TESTED`; malformed/failed
  output records `OUTPUT_INVALID`/`MODEL_FAILED` and fails closed. Plan
  persistence/recovery runs the review before auto-approval; blocking/failed or
  non-consistent findings force `PENDING` and readiness
  `PLAN_CONSISTENCY_REVIEW_REQUIRED`, while explicit `OWNER_APPROVED` authority
  is preserved. Reviews bind exact plan revision/hash, objective hash,
  PlanSummary digest, role/revision/route and sealed content digest; projections
  expose latest/history/findings and Office `PlanConsistencyPanel` renders
  status/verdict/digest/route/findings/stale/not-tested/failed/owner-required
  states plus real run action. No `PlanCritic`/new role.
- **Autonomy exceptions:** existing W1 domain/table wired to typed operator
  routes (`GET /autonomy-exceptions[?project_id&status]`,
  `GET/POST /projects/{id}/autonomy-exceptions`, `GET /autonomy-exceptions/{id}`,
  `POST /autonomy-exceptions/{id}/decide`) preserving PENDING-only one-way
  digest-bound decisions, idempotent replay, expiry transitions, forbidden-effect
  rejection and non-transferable exact draft/request binding. Never-delegable
  effects (`credentials`, `secret_access`, `isolation`, `production`,
  `deployment`, `destructive_migrations`, `data_deletion`, `security_exceptions`,
  `policy_changes`, `scope_widening`) fail closed before lookup and cannot be
  exempted even by an approved row. Audit events record ids/digests/status/actor
  only. Enforcement added to autonomous start reserved matters (typed
  `AUTONOMY_EXCEPTION_REQUIRED` creates one pending exact exception and autopilot
  waits for Owner; approval re-enqueues the same request), delivery merge
  (`deliver_candidate MERGE` and direct PR merge when active charter reserves/
  disallows external merge), and charter `maxRepairCycles` exhaustion
  (`OVER_BUDGET` exact exception). Tool-install budget remains a hard refusal.
  Decision Inbox renders/decides pending exceptions with exact digest/required
  reason/stale-expired-already-decided reload states/forbidden disable; Request
  workspace shows request-bound exception history and links to Inbox. EN/ES
  catalogs, accessible focus/error/loading/empty states and stale safety.
- **Full real browser journey:** extended `office/e2e-browser/intake-journey.mjs`
  (`FACTORY_W8_JOURNEY=1`, implies full fixture Worker/verifier/reviewers)
  drives real Core+Vite+Chromium with no API shortcut for user-facing steps:
  UI Project registration/configuration, provider/planner-role verification via
  capability probe, Home request, Request workspace PlanSummary prepare, real
  Planner consistency review run bound to summary digest, Blocked->Decision Inbox
  approval of pending delivery exception, autonomous fixture Campaign through
  independent verifier/reviewers to ACCEPTED Gate, UI follow-up from completed
  conversation creating one child with parent/source message link, 1440/834/390
  responsive overflow checks, Core restart persistence. Output/evidence label
  fake deterministic model, not live inference.
- **Config restore E2E:** new `office/e2e-browser/config-restore-journey.mjs`
  creates real source config/work state (Project/config, provider secret,
  runtime progress, execution profile/grant, autonomy charter, planner role via
  probe, intake work request), exports via `./factory config export` to mode
  0600 (stdout/stderr never log secret), stops source Core, creates fresh DB
  volume, validates via `./factory config validate` (non-mutating, mode kept),
  imports via `./factory config import`, verifies runtime/provider(secret
  redacted)/profile/charter/planner-role restoration, re-probes capability,
  proves old intake/campaign/events absent, and verifies restored Project/
  charter/provider in Office browser (Projects, ProjectDetail, Settings).
- **Fixture evals/traces:** `fixture_eval.rs` + embedded
  `native/fixtures/multi-stack-fixture-evals.json` (Cargo/Node/Python/Go/generic
  fixture-only corpus) compares scaffolding vs baseline totals/deltas for
  accepted delivery, repairs, interventions, wall time, tokens and cost with
  `productivityCapsApplied=false`, `fixtureOnly=true`,
  `liveProvider=NOT_TESTED`. `factory-fixture-evals` binary; Core
  `POST/GET /evaluations/fixture-matrix` persists immutable
  `evaluation_fixture_runs`, records sanitized matrix/arm events and calls
  existing OTLP plumbing: `StageSignalSink::record_evaluation` emits correlated
  parent/child spans (`factory.eval.fixture_matrix`/`fixture_arm`) and
  low-cardinality stack/arm metrics without secrets/source/objective bodies;
  tested with a real mock OTLP collector.
- **Docs/tests:** new contracts `plan-consistency-review.md`,
  `autonomy-exceptions.md`, `lead-conversation.md`, `fixture-evals.md`; updated
  `agent-roles.md`, `local-config.md`, `intake-follow-up.md`, contracts index,
  parity matrix, evidence `docs/evidence/w8-core-2026-12-23/`. Migration `0122`
  applied by `cargo xtask migrate`, reset-test-data classifies new tables, DB
  tests cover immutability/events. Residual NOT_TESTED: live provider/real
  agent evaluation and live-model consistency review, real host Tailscale,
  Windows/launcher/path policy (W9), real Compose browser run.

## W7 implementation notes

- `docs/contracts/local-config.md` finalizes `schemaVersion: 1`:
  `runtime` (officePort/defaultExecutionProfile/environmentBuilder image+digest+platforms+nixpkgs/storage/progress),
  `access` (local/tailscale + optional authKey/remoteAccessToken),
  `providers[]` (custom/bounded ids, adapter, display metadata, baseUrl,
  clear `apiKey`, authMode, model/models/bounds, pricing, funding, catalog),
  `executionProfiles[]` + default, optional `agentRoles[]`, `projects[]`
  (source/repository pinning, allowed/excluded paths, capabilities, quality,
  license, documentation baseline, platforms, planning, dependencies,
  environment.dynamicTools, charter), `tools` (acquisitionPolicy, catalog
  sources/entries, MCP server definitions/tokens) and `integrations`
  (github/tailscale). `factory.example.json` has every field with safe
  placeholders; unknown fields, older/newer versions and partial sections fail
  closed.
- One validated loader/resolver centralizes defaults/precedence for runtime and
  access: `env > factory.local.json > /settings/runtime persisted > defaults`.
  `EnvironmentBuilderSettings` now carries validated `image`/`digest` plus
  platforms/Nixpkgs; `factory.local.json` is discovered at repository root /
  `~/.config/factory` or explicit `FACTORY_CONFIG_FILE`; invalid files fail
  startup/resolution closed. New documented env overrides include
  `FACTORY_OFFICE_PORT`/`FACTORY_PORT`, `FACTORY_DEFAULT_EXECUTION_PROFILE`,
  `FACTORY_ENVIRONMENT_BUILDER_IMAGE/DIGEST`, `FACTORY_ACCESS_MODE`,
  `FACTORY_TAILSCALE_*`.
- Clear local single-owner secrets replace master-key AES-GCM: provider and
  GitHub credentials are stored in `credential_secret` columns (migration
  `0121_config_state_cleanup.sql` removes ciphertext/nonce columns, clears
  legacy material and disables affected connections with no legacy decrypt).
  `ProviderSecretKey`/`provider_secrets.rs` module, `FACTORY_MASTER_KEY_FILE`,
  Compose `master.key`, compose-init generation and e2e/provision master-key
  copies are removed; retired `master.key` files are scrubbed. Provider
  connection metadata (display name/models/funding/catalog) and GitHub
  default branch persist for lossless export; MCP server definitions and
  access config persist in new tables/column; config import bookkeeping table
  `config_imports` records digest/counts only. Internal service tokens remain
  generated/managed by compose-init and are not Owner-visible/exported.
- `PortableConfig::parse_and_validate` validates schema/version/unknown fields,
  bounded tokens/secrets, provider adapter/URL, profile routes/references,
  project source/path/policy/charter, catalog/MCP definitions, GitHub token
  shape and Tailscale rules. Core adds local-owner `GET /config/export`,
  `POST /config/validate`, `POST /config/import` on both control/Office API
  routers; root `./factory config export|validate|import <file>` targets the
  loopback Core endpoint and atomically writes export files mode `0600`.
  Import resolves/relinks project repositories and verifies pinned base commit
  before a single write transaction; refuses active Campaign/Run/lease or
  historical work-state references; replaces all config sections atomically
  (execution profile/charter/delivery-policy/agent-role/tool-policy immutable
  triggers are restored in-transaction); records `config.exported`/`imported`
  events and `config_imports` with counts/hash only, never secrets; audit
  details/events/validate/import responses are redacted and tests assert it.
- Tailscale: `access.mode=tailscale` requires enabled, valid hostname, exact
  private HTTPS Serve origin for that hostname and `integrations.tailscale`
  equality; `compose.tailscale.yaml` sets `FACTORY_ACCESS_MODE=tailscale`/
  `FACTORY_TAILSCALE_ENABLED=true`/hostname alongside exact origin;
  `serve.json` remains private HTTPS 443 over isolated Office Unix socket with
  `AllowFunnel:false`, no host port and no trusted identity headers. Tests
  cover validation/projection/overlay policy; live host device verification is
  NOT_TESTED and documented with exact commands.
- Office Settings/project copy updated to clear local single-owner secret
  language (with tests); no new Office config import UI was added (Core API +
  CLI only, per W7 minimum).
- Tests: portable-config schema/version/unknown/partial/tailscale/access/env
  precedence/atomic 0600 file; DB export→fresh import roundtrip of all
  sections/secrets/catalog/MCP/agent roles with work state absent; invalid
  commit/parse/active-work rollback; migration 0121 schema/triggers; Core API
  route roundtrip/redaction/audit; reset-test-data seed/classification and
  migration suite. Live real provider/Tailscale/Windows remain NOT_TESTED.

## W1 implementation notes

- Provider adapters are string adapter ids (`openai-chat-completions`,
  `codex-app-server`; `fixture` test seam). Seed provider ids remain data, not
  policy branches.
- Non-subscription billable providers are `METERED` Campaigns: no subscription
  admission or pre-authorized monetary envelope is required, and usage is
  recorded without a cumulative cap unless an optional inference envelope was
  created. Subscription-funded connections still require the exact
  request-scoped Owner admission.
- Migration `0115_provider_registry_and_autonomy_exceptions.sql` rebuilds
  `provider_settings`/`quality_receipts`, adds `autonomy_exceptions`, permits
  explicit `METERED` campaign inference mode and drops retired local-auth
  tables.

## W3 implementation notes

- Tools are validated data in `native/src/tool_registry.rs` (`ToolDefinition`
  kind/effect/capability/schema/scope/enabled, `read-only` and
  `workspace-write` packs, custom bounded catalog ids). Migration
  `0117_tool_registry.sql` persists catalog `tool_kind`/`scope_requirement`,
  seeds `list_dir`, `grep`, `patch_file`, `delete_file` and `rename_file`, and
  raises the deployment grant technical ceiling to 32 so an ordinary workspace
  pack plus MCP tools fits on one attempt.
- Core freezes resolved `toolDefinitions` into the Assignment; V3 derived packs
  include ordinary read/write/patch/delete/rename/run tools, and read-only packs
  omit `write_file` without failing. Worker/Supervisor enforce frozen
  allowed/excluded/hard-excluded paths, reject absolute/traversal/symlink
  escapes, bound read/write/list/grep/patch output and accept a no-write final
  for read-only packs.
- Workspace mutations `patch_file` (1..=64 unique exact-match edits, reject
  missing/ambiguous/overlapping hunks atomically), `delete_file` and
  `rename_file` update the Attempt worktree, invalidate prior check receipts
  and feed the normal candidate diff/check pipeline.
- Provider OpenCode/Codex prompts and tool schemas are generated from the
  frozen definitions; no `FIRST response MUST be write_file` requirement exists
  for read-only packs. See `docs/contracts/tool-capabilities.md`.

## W6 implementation notes

- Productivity caps replaced with high technical representation ceilings
  (configurable where practical): `lead.rs` (`MAX_WORK_GRAPH_UNITS=4096`,
  predecessors, graph tasks, 7-day check timeout technical ceiling, optional
  `SpecBudget` timeout), `agentic.rs` (4096 units/paths/requirements, 1024
  cases/acceptance), `planning/mod.rs` (open list bounds, high ceilings,
  removed R0 point gating/`expected_units>24`, optional stack ADR path),
  `autonomy.rs` (no fixed repair-point ceiling), `core.rs` (no fixed
  `AGENTIC_PLAN_MAX_ATTEMPTS=3`; project `planning.maxPlanRepairAttempts` with
  `null` unlimited and no "of 3" prompt). Prompts no longer mandate unit/check
  counts, AGENTS.md, OpenSpec or fixed methodology.
- Budgets are optional/nullable and visible: charter `AutonomyBudgets`, runtime
  progress/autonomy, and tool-grant policy `maxGrantsPerAttempt` /
  `maxReplansBeforeEscalation` (`null` = unlimited; TTL remains technical).
  Office editors no longer hardcode budgets and show explicit Unlimited.
- Evidence-delta no-progress: `ProgressPolicy` now has `enabled`,
  `identicalFailureThreshold`, `noDeltaThreshold`, `action`
  (`DIAGNOSE`/`ESCALATE`/`PAUSE`) and optional autonomy; wall-clock observation
  timeout removed. `progress.rs` tracks identical failure fingerprints and
  no-delta checkpoints; only verified evidence delta resets counters, and
  `ContinuationDecision::Pause` opens a `PAUSE` hold. Runtime env/config
  overrides and profile policy configure thresholds.
- Flexible planning/docs/DoD: project `documentationBaseline`
  (`none`/minimal/standard/custom), `platforms[]` and `planning` policy
  (`openspecRequired` default false, additional artifacts/reviewers, optional
  repair bound). `planning/docs.rs` drives documentation from the baseline (no
  AGENTS.md mandate), `dod.rs` derives coverage from
  `QualityPolicy.requiredKinds/requiredTags` and custom command kinds, and
  `project_has_engineering_docs` respects baseline `none`. Core lane floors and
  plan-review authority remain deterministic.
- Runtime storage/limits: validated `runtime_config::RuntimeConfig`
  (`StoragePolicy`, progress defaults, `EnvironmentBuilderSettings`) resolved
  `env > stored config > defaults`, persisted in
  `factory_settings.runtime_config_json`, exposed/updated via
  `/settings/runtime`. `GET /events` now returns paginated
  `{events,nextCursor,hasMore,limit}` using configured page size; project
  files/refs support bounded pages with `nextCursor`/`truncated` and Office
  load-more; event/provider-tool/agent-runtime payloads are deterministically
  bounded by `maxPayloadBytes` with hash/summary; retention default `null`
  no-op and cleanup allowlisted to rebuildable ephemeral caches only.
- Target Nix platforms: runtime `environmentBuilder.defaultPlatform`/
  `platforms[]` (validated bounded tokens, default `x86_64-linux`) and project
  `platforms[]`; Core selects the project's first supported platform and binds
  it through plan/spec/build/check/receipt metadata. Removed fixed
  `x86_64-linux`-only rejection in environment planning, environment builder
  request/policy/metadata/closure and runtime broker; Nix expressions are
  generated for the selected system. This is target Nix platform config, not
  Windows host support (W9).
- Migration `0120_core_runtime_storage_progress_platforms.sql` adds runtime
  config/project columns and rebuilds tool-grant policy revisions with nullable
  budgets. Office types/editors/panels/tests/i18n updated; contracts, example
  config and docs updated.

## W9 implementation notes

- Windows launcher: `factory-cli/src/bin/factory-launcher.rs` is the
  Windows-targeted binary; portable `factory-cli/src/windows_launcher.rs`
  implements option/env parsing (`--distro`/`FACTORY_WSL_DISTRO` required,
  `--machine`, `--factory-bin`), UTF-16/UTF-8 `wsl.exe --list --verbose`
  parsing with WSL version 2 enforcement, Podman Machine JSON parsing
  (`VMType` `wsl`/`wsl2`, running/stopped, `Rootful`), `podman info` rootless
  check, Compose check, `podman machine start` only for existing stopped
  machines on regular commands (never `doctor`), `\wsl.localhost\<distro>\...`
  / `\wsl$\<distro>\...` cwd translation constrained to the configured
  distribution and WSL2 ext4 policy, `wsl.exe -d <distro> --cd <linux> --exec
  <factory-bin> <args>` invocation, streamed stdio/exit-code propagation,
  credential-argument rejection with redaction, cleared child environment with a
  small Windows allowlist, and no Windows-native/host-network fallback.
  `factory-launcher doctor [--json]` runs check-only Windows preflight and
  invokes/merges the Linux `factory doctor`.
- `factory.ps1` is now a thin wrapper that locates `factory-launcher.exe` (or
  `FACTORY_LAUNCHER_BIN`), transports the PowerShell filesystem location
  through `FACTORY_LAUNCHER_WINDOWS_CWD` for Rust validation, forwards args and
  exits with the launcher code; it contains no compose/container logic or
  secrets. Real PowerShell/Windows execution is `NOT_TESTED`.
- Path policy: `factory-cli/src/path_policy.rs` implements deterministic lexical
  validation and Windows-display translation plus canonical/symlink filesystem
  validation and disjoint-root checks. It rejects Windows drive/verbatim/UNC
  paths, `/mnt/<drive>` and `/mnt`/Docker Desktop host mounts, pseudo/system
  paths, OneDrive/AppData, distribution HOME, `.`/`..`, non-canonical
  separators, escaping or dangling symlinks and duplicate/overlapping roots.
  Wired into `config::project_roots` (now rejects overlaps/duplicates instead of
  deduping), Supervisor workspace/state root validation, token/managed-env path
  validation, `doctor`, `start` and the launcher. The existing Rust worktree
  allocator is not claimed as this policy; per-Attempt materialization/cleanup
  remains existing Supervisor code and unverified on Windows.
- Unified CLI: `factory` adds `open` (Core `/health` check then platform opener:
  `wslview`/`explorer.exe`, `xdg-open` or `open`; never mutates containers) and
  `doctor [--json]` (`schema: factory.doctor.v1`) alongside existing
  start/status/logs/stop behavior. `factory-cli` now exposes a `factory_cli`
  library (`command`, `path_policy`, `report`, `secret_boundary`, `text`,
  `windows_launcher`) and `command::CommandRunner`/`SystemRunner` so Podman,
  Compose, image/digest, container inspect, openers and launcher probes are
  injectable in tests. Arg parsing keeps existing messages/exit codes and
  redacts secret-looking argument values in usage errors.
- Doctor is fail-closed and read-only: WSL2 kernel/host context (WSL1/unknown
  fails); workspace path policy for cwd, project roots, Supervisor workspace and
  state roots; loopback Core URL and container publication policy (generated
  `run_args` audit plus read-only container inspect for network mode, port
  bindings and host sockets when a container exists); Core model/Worker provider
  env allowlists; `0600` token-file inspection and runtime log token-leak scan;
  argv/environment secret-name boundary; Podman executable/rootless/Compose;
  OCI image presence and resolved `sha256` digest; host runtime binaries
  (`factory-supervisor`/`factory-worker`) when host execution is enabled; Core
  health (informational unless `FACTORY_CORE_URL` explicit). It never runs
  container/machine create/start/stop/remove commands and never prints values.
- Verification (local): `cargo test --locked -p factory-cli` (lib 40, factory
  bin 70, integration 14, launcher 0; total 124 passed); `cargo clippy
  --locked -p factory-cli --all-targets -- -D warnings` PASS; `cargo fmt --all
  -- --check` PASS. Evidence:
  `docs/evidence/core-w9-windows-2026-12-23.json`.
- Migrations: none added/touched (`0121_config_state_cleanup.sql` untouched).
  W7 portable `factory.local.json` work is untouched; doctor/launcher/path policy
  are integration points that can rebase onto W7.
- Real Windows host residual (`BLOCKED`/`NOT_TESTED`): no Windows 11 build, WSL2
  distribution, Podman Machine, `factory-launcher.exe` Windows compile/run,
  PowerShell wrapper, Windows browser open, Windows loopback/port forwarding,
  firewall, same-image run on Windows, Windows container E2E, real Windows
  crash/restart reconciliation or independent verification was exercised.

## W4 implementation notes

- Shared adapter registry `native/src/manifest_adapters.rs` is data-driven and
  used by dependency planning, knowledge inventory, project discovery and
  stack detection. It covers Nix/devenv/flake conventions, Cargo, npm/pnpm/
  yarn/bun `package.json` + lockfiles, Python pyproject/requirements/Poetry/uv/
  Pipfile, Go modules and explicit generic evidence for unsupported manifests.
  Scans are bounded, deterministic, committed-tree-only for Core evidence and
  report truncated/skipped counts; library rows carry adapter/ecosystem/
  manifest/section/version constraint/pinned/provenance/occurrence counts.
- Generic `DependencyPlan`/`DependencyStrategy` replaces the Cargo-shaped
  plan: `NIX_PROVIDED` (no broker/Cargo fetch), `VENDOR_CACHE` only with
  committed vendor evidence, `BROKERED_FETCH`/`BOTH` with adapter-selected
  trusted command templates and pinned lock/manifest digests, `UNSUPPORTED`
  for unknown manifests, and `NOT_REQUIRED` only when no dependency/environment
  manifests exist. `StackDecision` no longer derives a plan from language;
  Core computes/attaches the plan from the committed base tree and policy.
- Project config gains `dependencies` (`mode`, `adapters`, `excludedAdapters`,
  `manifestPaths`, `ignoredPaths`, `registries`, `egressHosts`) with validation,
  config hash coverage and migration `0118_dependency_knowledge_config.sql`.
  `factory.example.json` and `docs/contracts/local-config.md` include it.
- Broker/service/acquire binary validate adapter id, adapter path shape and
  adapter receipt identity, use trusted adapter command templates and produce
  deterministic adapter-driven SBOM/license/advisory evidence (advisory
  `NOT_CHECKED`, unknown licenses `UNKNOWN`). Worker forwards the frozen
  primary adapter request, rejects unsupported generic plans and keeps
  Nix-provided plans non-acquiring/fixture-safe. Runtime broker defaults,
  Compose registry/egress env and dependency image contents are multi-ecosystem
  and not Cargo-only.
- Core knowledge/explorer inventory and `ProjectDiscovery.inventory` use the
  shared committed-tree scanner; `detect_knowledge_gap` checks pinned/range
  semantics across all adapter occurrences. See
  `docs/contracts/dependencies-knowledge.md`.

## W5 implementation notes

- Migration `0119_environment_revisions.sql` adds mutable `environment_heads`
  (CAS pointer per `ACTION`/`CAMPAIGN` scope), append-only
  `environment_revisions` (seq 0 base, canonical `revision_sha256`, parent,
  base plan/spec hashes, ordered installed tool/store/closure metadata, frozen
  license policy/hashes, builder/nix/devenv identity and attestation),
  idempotent `environment_tool_installs` audit and
  `candidate_environment_revisions`; it binds execution check receipts,
  candidates and quality receipts to `environment_revision_sha256`/seq, adds
  `project_configs.environment_dynamic_tools_json` and the `INSTALL_TOOL`
  catalog/tool contract. Old immutable plan/spec/campaign-env/receipt tables
  are untouched.
- `ProjectConfig`/`NewProjectConfig` expose validated `environment.dynamicTools`
  (`enabled=true`, `autoInstall=true`, `licensePolicy="project"` or explicit
  narrow `{allowed,denied,allowUnfree}` snapshot, `maxToolInstalls=null`
  unlimited) in the config hash, persistence, example config and Office types;
  the active autonomy charter's optional `maxToolInstalls` is also enforced.
- `install_tool` is a bounded data-driven tool (`package`, optional `attr`,
  `version`, `reason`; expressions/URLs/store paths/network flags rejected),
  included in derived V3/ordinary packs, prompts and schemas. Core
  `POST /worker/install_tool` checks service auth, live Worker lease/provider
  session/grant, dynamic policy/license/budget, records the idempotent request,
  calls the digest-pinned builder install operation and atomically inserts the
  new revision + CAS head + audit event + stale Gate invalidation; failures
  leave the previous head and receipts unchanged and return a typed tool error.
  The Worker keeps the same attempt/lease/session/generation, updates the
  in-memory active revision, clears passed checks and reruns them.
- Environment execution/check bindings and builder/broker check requests/
  results carry the active revision hash/sequence and tool bin `PATH` overlay.
  Core/worker/verifier reject stale/mismatched revision receipts; the Gate
  requires environment-required candidates to match the active revision with
  an executed PASS verifier receipt and PASS execution receipts for every
  frozen check, allows revision-scoped verifier retries while preserving old
  immutable rows, and explicitly blocks stale evidence with
  `ENVIRONMENT_REVISION_STALE`. Explicit head rollback is audited.
- Environment projection/readiness and Office types/panel include
  `environmentHead`, `activeRevision`, `revisions[]`, installed tools, dynamic
  policy and stale state.
- Office environment revision panel component test and EN/ES copy updated;
  real Chromium/Compose browser acceptance remains NOT_TESTED.
- Verification: focused DB revisions tests (immutability/CAS/idempotency/
  policy/budget/license/stale-Gate), project config dynamicTools test, test
  builder install, broker request-shape test, worker `install_tool` parse +
  check-clear/rerun test; see delivery log for command results.

## Open reconciliation items (W0 findings)

- Decide/reconcile ADR-0034 historical V1/V2 read-only evidence against
  ADR-0006/ADR-0051 no-legacy rule. Default direction: remove dual-read paths
  unless a concrete historical-evidence requirement appears; record in tracker.
- ~~Review ADR-0050 agent-tool policy fields `max_replans_before_escalation` and
  `max_grants_per_attempt` against the Owner's no-productivity-limits decision.~~
  **W6 resolved:** both are optional nullable budgets (`null` = unlimited,
  visible in Office); TTL remains technical.
- ~~Reconcile `docs/product/office-configuration.md` and other docs describing
  enrollment/sessions/cookies/master-key encryption with W1/W7 behavior.~~
  **W7 resolved:** local direct access + clear local single-owner secrets, no
  master key/encryption layer; docs/contracts/compose updated.
- `docs/architecture/decisions/ADR-0027-optional-tailscale-access.md` remains
  `Proposed`; keep Tailscale overlay behavior and update status only when verified.

## Delivery log

| Date | Wave/WP | Subagent(s) | Result | Branch/PR | Notes |
|---|---|---|---|---|---|
| 2026-12-22 | W0 | orchestrator | ADR-0051, local-config contract, tracker, example skeleton created | phase4/core-w0-foundations | skill + inventory in progress |
| 2026-12-22 | W0 | skill-author | `.agents/skills/core-engineering/**` created; AGENTS.md linked; minor wording fix by orchestrator | phase4/core-w0-foundations | doc/test validation only; no product tests |
| 2026-12-22 | W0 | explore | `docs/implementation/core-hardcode-inventory.md` consolidated; W1-W9 ownership/risks recorded | phase4/core-w0-foundations | read-only audit; line numbers approximate |
| 2026-12-22 | W0/W1 | orchestrator | Added `.agents/skills/core-integration/**` (SKILL + surface map + consumer checklist), AGENTS.md link; improved `core-engineering` to general principles instead of session-specific rules | phase4/core-w1-provider-access | docs/skill only; links verified |
| 2026-12-22 | W1-A | provider-registry | Dynamic ProviderRegistry/Connection, adapter ids, funding metadata, discovery strategies; removed static routes/allowlists. 116 lib tests pass in isolated copy; 19 external caller errors fixed by orchestrator; migration 0115 written | phase4/core-w1-provider-access | core/Office integration pending |
| 2026-12-22 | W1-C | autonomy-intake | Single AUTONOMOUS mode, provider-agnostic autonomy/risk, allow-all scope, optional budgets, minimal autonomy_exception domain/DB. Lib tests 88 pass; module declarations + migration + lead allow-all patched by orchestrator | phase4/core-w1-provider-access | core/issue-intake integration pending |
| 2026-12-22 | W1-D | office-w1 | Removed enrollment/login/device/CSRF UI; direct local access + AccessStatus; Home single autonomous flow/provider-agnostic profiles/funding; i18n/tests: typecheck/lint/lint:typed/knip/test 587 pass | phase4/core-w1-provider-access | backend `/access/status`, no-mode intake, generic funding route pending in Core |
| 2026-12-22 | W0 | orchestrator | PR #117 merged to main (`ea0a7212`); repo clean-up + W1 stacked branch continues | `main` / `phase4/core-w1-provider-access` | W0 6/6 checks green |
| 2026-12-22 | W1 | orchestrator | Integrated core/migration 0115: provider adapter ids, removed auth routes/session middleware, single AUTONOMOUS intake, optional budgets, local `/access/status`, generic custom provider + METERED billable funding (no subscription admission/envelope required for API-key providers). `factory-core` bin tests 170/170 pass. Parity check PASS. | `phase4/core-w1-provider-access` | full lib/workspace/Compact tests pending |
| 2026-12-22 | W1 | deploy-compose-cli | Removed operator token/enrollment from Compose/init/factory/factory-cli/deploy entrypoint; adapter defaults `openai-chat-completions`/`codex-app-server`; factory-cli 63 tests + compose-init 2 pass; Tailscale overlay unchanged/preserved | `phase4/core-w1-provider-access` | no real stack run |
| 2026-12-22 | W1 | office-w1 + e2e scripts | Office direct access/AccessStatus/single autonomous flow/provider-agnostic UI; scripts/xtask/office e2e harness updated for no enrollment/operator token; Office 588 tests + build/lint/knip PASS; Python E2E 304 + Node 48 + xtask 71 PASS | `phase4/core-w1-provider-access` | real Compose/browser NOT_TESTED |
| 2026-12-22 | W1 | orchestrator | Verification pass: fixed fixture drift from adapter ids/autonomous profile requirements/metered funding, removed Core env default provider/model, added METERED campaign mode + regression, governance/hygiene/migrate/clippy/fmt PASS | `phase4/core-w1-provider-access` | full workspace CI pending |
| 2026-12-23 | W1 | orchestrator | PR #118 merged to `main` (`85833c4c`); all 6 required checks green; duplicate push/edit workflow runs cleaned up and flaky Settings locale assertion stabilized in W2 | `main` / `phase4/core-w2-policy-taxonomy` | W1 closed; W2 PR #119 rebased on merge commit |
| 2026-12-23 | W2 | orchestrator + subagents | W2 policy taxonomy, project license policy snapshots/builder validation, Office/docs/fixtures updates; PR #119 merged to `main` (`88bec78b`) with all 6 required checks green | `main` | full rootless Podman/Tailscale/live-provider not tested |
| 2026-12-23 | W5 | subagent | Mutable environment head/revisions migration 0119, dynamicTools config, automatic bounded `install_tool` Core/Worker/builder/broker path, revision-aware checks and stale Gate revalidation, explicit rollback, projections/Office panel/copy, contracts/tracker/inventory/docs updated | `phase4/core-w5-mutable-environment` | focused DB/config/worker/builder/broker/Office tests; real Nix/Podman install, live Compose and browser revision states NOT_TESTED |
| 2026-12-22 | W4 | subagent | Shared manifest adapter registry + committed-tree multi-manifest knowledge inventory; generic Nix-first/generic DependencyPlan and strategy selection; adapter-driven broker/service/acquire/worker/runtime defaults; project dependency policy migration 0118; contracts/example/tracker updated; tests added | `phase4/core-w4-dependencies-knowledge` | Core bin 173 pass; worker bin 59; supervisor bin 24; targeted lib modules (manifest_adapters 7, knowledge 5, dependencies 6, broker 10, service 9, stack 12, project_import 16, project_configs 8, agentic 18, planning 16, db/sqlite authorization + execution deps) pass; broker HTTP/podman/live tests pass; clippy -D warnings, fmt, check --workspace --tests, architecture/hygiene, reset-test-data, Office typecheck + 19 focused tests pass; real live registry acquisition, real Podman image build and browser Compose NOT_TESTED |
| 2026-12-23 | W6 | subagent | Flexible planning/docs/workflow, no productivity caps, nullable visible budgets, evidence-delta progress, storage pagination/payload/retention, target Nix platforms, migration 0120, Office/docs/tests | `phase4/core-w6-flexible-workflow-limits` | see W6 implementation notes and final verification report |
| 2026-12-23 | W7 | subagent | Portable `factory.local.json` schema/loader/export/validate/import, clear local single-owner secrets + migration 0121, `factory.example.json`, Core routes + `./factory config`, MCP/access persistence, Tailscale config validation/overlay policy, docs/tracker/Office copy/tests | `phase4/core-w7-portable-config` | PASS: fmt; workspace check (`--features test-support --tests`); clippy workspace all-targets/all-features `-D warnings`; `cargo xtask migrate` (0121 applied); reset-test-data shell test; architecture governance; Office typecheck/lint/lint:typed/594 tests; office parity checker; factory-cli 54+9 tests; xtask 71+2 tests; Python E2E 306 tests; recovery provision 5 tests; targeted native lib portable_config 8, access_status 4, runtime_config 4, runtime_settings 2, model_routing 5, github_sync 11, db issue_intake 12, delivery 42, runtime builder 5; `factory-core` full 174/174; shell `factory config` mock export mode 0600; repo hygiene strict PASS. Real host Tailscale device/remote HTTPS, live provider, real Compose browser and Windows remain NOT_TESTED. |
| 2026-12-23 | W8 | subagent | Lead chat context/redaction + PlanSummary questions; Planner role/route consistency review, migration 0122 immutable reviews, blocking/owner gating and Office panel; autonomy exceptions routes/UI/enforcement (reserved start, delivery merge, repair budget, forbidden effects); W8 real browser journey; fresh-volume config restore E2E; deterministic multi-stack fixture evals + correlated OTLP spans/metrics; docs/contracts/parity/evidence | `phase4/core-w8-lead-evals` | see final verification report: fmt/check/clippy, targeted native + Core bin tests, xtask migrate, reset-test-data, Office typecheck/lint/lint:typed/full 606 tests/build/parity, W8 Chromium journey PASS, config-restore Chromium E2E PASS, fixture-evals report; live provider/real-agent/Compose/Tailscale/Windows NOT_TESTED |
| 2026-12-23 | W9 | subagent | Windows launcher + portable WSL2/Podman Machine preflight, WSL2 ext4 path policy (symlink/overlap rejection), unified `factory open`/`doctor [--json]` with injectable runner and read-only checks, thin `factory.ps1`, docs/evidence; no migration | `phase4/core-w9-windows` | `cargo test --locked -p factory-cli` 124 passed; clippy/fmt PASS; architecture/hygiene checks PASS; real Windows 11/WSL2/Podman Machine host verification `BLOCKED`/`NOT_TESTED` |
| 2026-12-23 | W5/W6 | orchestrator | Merged W5 PR #122 (`0bed1372`) and W6 PR #123 (`04cff491`) after all 6 checks green; fixed generated agent-tool drift, paginated `/events` consumers, progress-policy fixture migration and deterministic intake fake-model timeout | `main` | tests/checks green on candidate heads |
| 2026-12-23 | W7/W8/W9 | orchestrator | Final stacked PRs #124/#125/#126 all green; tracker consolidated with W8/W9 notes, migrations 0121/0122 and residual NOT_TESTED/BLOCKED items; merged to `main` | `main` | real Windows host/live provider/host Tailscale/Compose/Nix remain NOT_TESTED/BLOCKED |
