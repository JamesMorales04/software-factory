# Phase 4 Wave 1 — project exclusions, auto-configure and remote sync

**Status:** implemented Core + Office slice; implementer self-tests only.
**Date:** 2026-12-22.

## What changed

- **Allow-all path policy enforced:** `ProjectConfig` and `ActionSpec` now carry
  `excluded_paths` (serde-defaulted; persisted in migration `0112`). New
  projects default to `allowed_paths = ["."]` and empty exclusions. Core copies
  project exclusions into ActionSpecs, and `update_project_config` validates
  them. Worker write decisions/source-context filtering and Verifier changed-path
  scope checks enforce safe paths, hard exclusions and configured exclusions
  while retaining legacy narrower `allowed_paths` compatibility.
- **Project sync API:** `GET /projects/{id}/sync` synthesizes or returns the
  durable sync projection (`UP_TO_DATE`, `BEHIND`, `DIVERGED`, `LOCAL_ONLY`,
  `FETCH_ERROR`, `UNKNOWN`). `POST /projects/{id}/sync` performs a hardened
  bounded `git fetch` into `refs/factory/sync/<branch>` without changing the
  working tree, classifies ancestry, persists `FETCH_ERROR` on bounded failure,
  and advances the Project base/config hash transactionally only for a
  fast-forward `BEHIND` result via `advance_project_base_for_remote_sync`.
  GitHub sources use the existing encrypted credential; public HTTPS/local
  sources work without credentials; uploaded/local-only projects return
  `LOCAL_ONLY`.
- **Automatic project configure:** `POST /projects/{id}/configure` runs bounded
  repository discovery, sets allowed paths to `["."]`, preserves exclusions,
  derives capabilities/quality contract from discovery evidence (repository-edit
  + detected toolchains/browser), persists discovery and returns a short
  summary. This is the deterministic precursor to the conversational Lead
  onboarding agent.
- **Office:** Project list “Configure” calls auto-configure (no technical config
  modal). Project Detail replaces manual allowed paths/capabilities/quality
  profile editing with read-only Lead-derived fields, an exclusions-only editor,
  a repository-sync panel, **Configure project** and **Update project** actions,
  and keeps discovery/evidence visible. i18n updated in English and Spanish.
- **Wave 0 helper fix:** `set_project_excluded_paths` now routes through
  `update_project_config`, recomputing revision/config hash instead of bypassing
  them.

## Verification

- New/updated Rust tests: `project_import::tests` (14), `db::project_configs`
  (6), `db::wave0_contracts` (4), Worker bin (50), Verifier bin (13), Core
  `project_sync_and_configure_are_core_governed` (sync GET, configure, persisted
  fetch error); `cargo clippy --locked -p factory-native --all-targets
  --all-features -- -D warnings`.
- Office: `npm run typecheck`, `npm run lint`, `npm run lint:typed`, `npm run
  knip`, `npm test` (603 jsdom tests), updated Projects/ProjectDetail tests.
- **NOT_TESTED / pending:** live HTTPS/SQLite remote fetch against a real
  private remote, real dynamic Nix package resolution/installation, the
  conversational Lead onboarding/chat/Plan Summary UI, autonomy exception gate,
  semantic-review always-on, context/handoff Worker integration, oracle digest
  enforcement in Verifier/Gate, Windows and the full browser autonomous journey
  remain for Waves 2–4. The deterministic configure heuristic is explicitly a
  placeholder for the Lead-driven onboarding agent.
