# Rust E2E cutover slice — 2026-11-25

**Status:** partial parity slice. Python remains the canonical runner. No CI,
Compose topology or product runtime change is included in this document. The
real `start` validation is **BLOCKED** by a product-side runtime preflight
defect; the harness itself reaches the readiness boundary and captures the
failure durably.

## Candidate

- Worktree branch: `factory/automation-cutover-20261125`
- Base: `97ab9440c9d56bda77bd4306a6e660c08a529aae`
- Slice commits: `2179f94c`, `7b9da311`, `f039b901`, `521d11fa`, `3c3f7977`
- Rust target: `xtask` binary `factory-e2e` (`xtask/src/bin/factory-e2e.rs`,
  `xtask/src/e2e_harness/`)

## What was ported

| Area | Rust owner | Parity reference | Tests | Status |
|---|---|---|---|---|
| `start` | `factory-e2e start` | `compose_intake.start` + `common.wait_*` | ownership-before-down, one-shot/readiness helpers, fake-runner start guards | **IMPLEMENTED**, real Compose BLOCKED |
| `common` | `factory-e2e init-run/prepare/snapshot/restore/manifest/diagnostics/cleanup` | `common.py` | run marker JSON+legacy, state truthiness, confinement, snapshot index/symlink, manifest PASS/PARTIAL rules, cleanup KEPT/SKIPPED | **IMPLEMENTED** |
| `recovery` plan/verdicts | `factory-e2e recovery plan/classify/checks` | `real_recovery.plan_document`, `classify_*`, `barrier_failures`, `authorization_problems`, `environment_binding_problems`, `contract_mismatch` | Python golden fixtures for plan and six verdict cases | **IMPLEMENTED (pure)**; live `execute` **BLOCKED** |
| `bind` | `factory-e2e bind --plan/--apply` | `real-recovery-bind.py`, `real_recovery_profile.py` | plan fixture equality, profile mismatches, token mode/length, fake HTTP full apply sequence, Origin/token confinement | **IMPLEMENTED**; real Core apply **NOT_TESTED** |
| `provision` | `factory-e2e provision --check/--apply` | `real-recovery-provision.sh` | fake-Podman sequence: bundles before Core, digest guard, row copy after migration, unmigrated DB abort | **IMPLEMENTED**; real apply **NOT_TESTED** |

The Rust API client only accepts plain HTTP to `127.0.0.1`, `::1`,
`localhost`, `core`, `core-control`, `supervisor`, `worker`, `model-fixture` or
`git-fixture`; it never follows redirects, caps a response at 1 MiB before and
during parse, exposes only a bounded uppercase code, and takes a token from
`FACTORY_OPERATOR_TOKEN` or a `0600` file, never argv. `factory-e2e-core`
retains the existing fixed bootstrap argv, `O_NOFOLLOW`, mode `0600` and
inode-bound unlink.

## Parity evidence

- `scripts/e2e/fixtures/parity/bind-plan.json`
- `scripts/e2e/fixtures/parity/recovery-plan.json`
- `scripts/e2e/fixtures/parity/recovery-verdicts.json`
- `scripts/e2e/tests/test_rust_parity.py` (opt-in via `FACTORY_E2E_BIN`)
- Rust: `cargo test -p xtask --bin factory-e2e --locked` → **49 passed**
- Rust: `cargo clippy -p xtask --all-targets --locked -- -D warnings` → **PASS**
- Python parity: 5 tests → **PASS**

## Real Compose validation

Environment: canonical dev image, host rootless Podman 6.1.4, candidate project
`software-factory-e2e-rustcut-20261125`, port `18991`, run directory
`/var/tmp/factory-e2e/rustcut-20261125`, `--github fake`, fixture provider, no
paid inference.

1. `prebuild` built all 15 candidate-built services and wrote
   `factory-e2e-prebuild-v1` bound to the exact SHA/tree. **PASS**
2. `start --no-build` brought up the stack; `init` and the three bundle
   one-shots exited 0; Core became healthy; `runtime` stayed unhealthy with
   `nested runtime engine must be a rootful engine inside the rootless outer
   container`, so `supervisor` never listened. **FAIL (BLOCKED)**.
3. Durable failure capture (compose ps, inspect fields, redacted logs) is in
   the run directory and evidence log. The stack was removed with `down -v`;
   UAT ports/projects were not touched.

Root cause (product, not harness): the nested engine is rootful. Docker
`/v1.40/info` reports `Rootless: false` at the top level,
`/v1.40/libpod/info` reports `host.security.rootless: false`, but
`runtime_broker.rs::preflight` reads `/host/security/rootless` from the Docker
`/info` response, gets `null`, and fails closed. A realistic fake that returns
the Docker shape is required before this check can distinguish rootful from
rootless. The Podman broker author owns that repair; this slice does not modify
`runtime_broker.rs`.

Evidence:

- `identity-facts-evidence-20261119/round-20261125-deepseek/automation-cutover-20261125-failure-capture.log`
- `identity-facts-evidence-20261119/round-20261125-deepseek/automation-cutover-20261125-runtime-engine-identity.log`
- `/var/tmp/factory-e2e/rustcut-20261125/failure-20261125T211950Z/failure-capture.txt`

## What remains before cutover

1. Merge/apply the product runtime preflight repair and rebuild the candidate.
2. Re-run `prebuild → start` on a fresh owned project and capture a healthy
   `runtime`, `supervisor`, `worker`, Core `/health` and `/core-api/health`.
3. Run `snapshot`, `cleanup`, and a second clean `start` to prove repeatability.
4. Run `bind --apply` against the healthy disposable Core with a real
   `0600` operator token and verify the exact grant.
5. Run `provision --check` against the disposable source volumes; run
   `provision --apply` only under a separate credential-copy authorization.
6. Only then propose changing `.github/workflows/compose-e2e.yml`, retiring the
   Python runner and deleting the shim. **This slice does not do that.**

`recovery execute` remains blocked: it requires a fresh owner authorization
envelope for paid inference and the Core database reconciliation path. The
deterministic plan/verdict contract is ported and tested; live recovery is
`NOT_TESTED` and must not be reported as a pass.
