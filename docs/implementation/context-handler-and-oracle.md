# Context handler, bounded read-only tools and acceptance-oracle slice

**Status:** initial deterministic Core/Worker slice; implementer self-tests only,
not independent verification or acceptance. **Date:** 2026-12-21.

**Contracts:** context policy (`CAP-057`) and autonomy/quality audit findings
P0-8 (context handler + tools) and P0-4 (independent acceptance oracle).

## Context handler and read-only tools

- New pure module `native/src/context.rs` provides:
  - `ContextBudget` with the 70% compaction trigger, observed provider usage
    preference and a conservative 4-bytes/token fallback;
  - `ContextHandler`, which clears old tool results first, produces
    deterministic bounded compact notes, emits a validated `HandoffSummary`
    after at most two consecutive compactions, and defines deterministic
    commit/candidate-tree/evidence probes that reset the compaction budget only
    after confirmation;
  - `rank_repo_paths` deterministic repo-map ranking (changed paths, objective
    and frozen-check terms, shallow entry points) that never adds files outside
    the authorized filter;
  - bounded `read_file_bounded` (16 KiB/120 lines), `list_directory_bounded`
    (200 entries) and `grep_bounded` (50 matches/8 KiB, 200 files) helpers with
    traversal/symlink rejection, sensitive path/content filtering and an
    explicit `untrusted` result flag.
- The Worker's `load_source_context` now ranks the already authorized,
  sensitive-filtered Git snapshot with the repo map while keeping the existing
  16-file/64 KiB bound and the prompt contract for all three provider paths.
- The compaction/handoff state machine and bounded read-only helpers are
  deterministic library primitives with unit tests; they are not yet driven by
  the Worker turn loops or granted by Core tool packs. Model-visible read tools
  and provider-session handoff wiring remain the next slice.

## Acceptance-oracle slice

- New pure module `native/src/acceptance_oracle.rs` defines an immutable
  `AcceptanceOracle` bound to exact Action/Project/base/request identity,
  quality profile, source (`OWNER`, `INDEPENDENT_MODEL`, `DETERMINISTIC`),
  validated mixed checks and a canonical SHA-256 digest over acceptance and
  negative checks. It rejects missing required kinds, negative checks that
  expect zero, tautological commands (`true`, `echo`, trivial `sh -c true`),
  and digest/identity tampering.
- Migration `migrations/0110_acceptance_oracle.sql` adds the append-only
  `acceptance_oracles` table (immutable update/delete triggers, one oracle per
  Action/base commit). `Database::save_acceptance_oracle` is idempotent for an
  exact replay and rejects a different oracle for the same frozen identity;
  `acceptance_oracle_for_action` reloads and revalidates it.
- Operator-authenticated Core routes `POST`/`GET
  /actions/{id}/acceptance-oracle` (registered on both API routers) let an
  operator freeze and inspect these checks as `OWNER` source. Creating a frozen
  oracle records `quality.acceptance_oracle_frozen`.
- **NOT_TESTED / pending:** an independent model role that derives oracle checks
  from the raw request without the Lead proposal or candidate, verifier
  execution of oracle checks, receipt `oracleDigest` binding and Gate
  enforcement remain pending. Existing verifier/Gate behavior is unchanged.

## Verification and limits

- Unit tests: `context::tests` (budget threshold, clear-before-compact ordering,
  two-compaction handoff/probes, deterministic repo-map ranking, bounded tool
  caps/traversal/sensitive filtering) and `acceptance_oracle::tests` plus DB
  persistence/idempotency/conflict test.
- Core integration test
  `acceptance_oracle_api_freezes_owner_oracle_once_and_rejects_conflict` covers
  both routes, replay, conflict, trivial-command rejection and persistence.
- Worker unit suite (`factory-worker`, 47 tests) passes with the repo-map
  ranking integration.
- **NOT_TESTED:** real provider handoff/continuation, Core tool-pack grants for
  model-visible read-only tools, independent oracle derivation, and Office
  consumers of future oracle projections.
