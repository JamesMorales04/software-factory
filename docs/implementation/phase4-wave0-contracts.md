# Phase 4 Wave 0 — contracts for autonomous project policy, verification and sync

**Status:** domain/persistence/planning contracts implemented; implementer
self-tests only. **Date:** 2026-12-22.

This is the first slice of the Phase 4 product redesign: the Lead becomes the
brain of the operation, paths become allow-all with exclusions, verification
becomes stack-agnostic, projects get autonomy charters and remote-sync state,
and Lead plan summaries/questions become durable contracts. UI/API wiring and
runtime enforcement land in the following waves.

## Path policy

- New `native/src/project_policy.rs`: default allow-all; optional excluded path
  list (`excluded_paths_json`, migration `0112`) with exact/prefix/`*` matching;
  hard exclusions for `.git`, `.env*`, SSH/cloud/container credential paths,
  secret/credential/password components and `.pem/.key/.p12/.pfx`.
  `path_write_allowed` rejects traversal/unsafe paths, hard exclusions and
  configured exclusions.
- `Database::get_project_excluded_paths` / `set_project_excluded_paths` persist
  the list and record `project.excluded_paths_updated`.
- **Not yet enforced:** the Authorizer/Worker/Verifier still use the legacy
  allowed-path checks in production; switching them to the exclusion policy is
  Wave 1.

## Project sync state

- New `native/src/project_sync.rs` with states `UP_TO_DATE`, `BEHIND`,
  `DIVERGED`, `LOCAL_ONLY`, `FETCH_ERROR`, `UNKNOWN` and deterministic
  classification.
- Migration `0112` adds `project_sync_states`; DB upsert/get + audit event exist.
- **Not yet wired:** remote fetch/update endpoints and Office status/Update
  button are Wave 1.

## Stack-agnostic verification and Definition of Done

- `native/src/planning/stack.rs` no longer rejects arbitrary bounded
  language/framework selections. The four options remain suggestions only;
  arbitrary stacks validate through a concrete covering `EnvironmentProposal`
  (no hardcoded language allowlist). Legacy option selections keep their
  capability check.
- `native/src/planning/dod.rs` removes the Rust/TypeScript/Python/Go `match`
  and the `test -s README.md` fallback. New
  `build_definition_of_done_with_commands` derives `env-<key>` checks from
  environment commands, accepts extra functional/negative env checks, and
  requires test + functional + negative coverage; missing coverage is an
  explicit error. Legacy callers without commands get explicit fail-closed
  `false` placeholders instead of a false-green README check.
- Core's main planning/repair DoD call sites use the command-aware builder when
  an environment proposal is present; the stack-selection prompt now describes
  suggestions as advisory and allows arbitrary bounded stacks with concrete
  proposals.
- New `native/src/verification_contract.rs` defines the language-agnostic
  verification contract (dimensions + provenance + environment-command
  derivation) for Wave 1 integration.

## Autonomy charter and Lead conversation contracts

- New `native/src/autonomy_charter.rs`: versioned per-project
  `AutonomyCharter` (scope, exclusions, cost/time/repair/tool-install budgets,
  external effects, reserved actions, deterministic hash and
  `requires_human_approval` boundary), `PlanSummary` with digest and
  `LeadQuestion` (`CHOICE`/`FREE_TEXT`) with answer state.
- Migration `0113` adds immutable `autonomy_charters` (only `active` may change
  on activation), `lead_plan_summaries` and `lead_questions`; DB methods record
  idempotent charter revisions, activation, summaries and question lifecycle
  events.
- **Not yet wired:** chat/Plan Summary UI, automatic policy derivation and
  exception-gate behavior are Waves 1–2.

## Verification

- `cargo fmt --all`, `cargo clippy --locked -p factory-native --all-features
  --all-targets -- -D warnings`.
- New tests: `project_policy` (4), `verification_contract` (6),
  `autonomy_charter` (5), `project_sync` (3), `db::wave0_contracts` (4),
  `planning::stack` (12), `planning::dod` (5), `planning_pipeline`.
- `cargo test --locked -p factory-native --lib planning` (213 passed) and
  `cargo test --locked -p factory-native --features test-support --bin
  factory-core` (169 passed).
- **NOT_TESTED / pending:** production enforcement of exclusions, dynamic
  Nix package resolution/installation, Lead onboarding/chat UI, autonomy
  exceptions, remote fetch/update, Windows and browser E2E — scheduled for
  Waves 1–4.
