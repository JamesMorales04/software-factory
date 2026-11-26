# Rust E2E cutover slice — 2026-11-25

**Status:** partial parity slice with a green real `start`. Python remains the
canonical runner. No CI, Compose topology or product runtime change is included
in this document. `restore`, `provision --check/--apply` and live recovery
remain `NOT_TESTED`/`BLOCKED` as recorded below.

## Candidate

- Worktree branch: `factory/automation-cutover-20261125`
- Base: `97ab9440c9d56bda77bd4306a6e660c08a529aae`
- Slice commits: `2179f94c`, `7b9da311`, `f039b901`, `521d11fa`, `3c3f7977`,
  `c5fcfddf`, `1a402773` (cherry-pick of the reviewed Podman fix
  `84917fe4`), `d2bb69f7` (reviewed follow-up `5d0e9f9b`), `34a7d4da`,
  `b1a6e539`
- Rust target: `xtask` binary `factory-e2e` (`xtask/src/bin/factory-e2e.rs`,
  `xtask/src/e2e_harness/`)

## What was ported

| Area | Rust owner | Parity reference | Tests | Status |
|---|---|---|---|---|
| `start` | `factory-e2e start` | `compose_intake.start` + `common.wait_*` | ownership-before-down, one-shot/readiness helpers, fake-runner guards; real Compose twice | **PASS** |
| `common` | `factory-e2e init-run/prepare/snapshot/restore/manifest/diagnostics/cleanup` | `common.py` | run marker JSON+legacy, state truthiness, confinement, snapshot index/symlink, Compose null-volume parsing, manifest PASS/PARTIAL rules, cleanup KEPT/SKIPPED, durable failure capture | **snapshot/cleanup PASS**; restore **BLOCKED** |
| `recovery` plan/verdicts | `factory-e2e recovery plan/classify/checks` | `real_recovery.plan_document`, `classify_*`, `barrier_failures`, `authorization_problems`, `environment_binding_problems`, `contract_mismatch` | Python golden fixtures for plan and six verdict cases | **IMPLEMENTED (pure)**; live `execute` **BLOCKED** |
| `bind` | `factory-e2e bind --plan/--apply` | `real-recovery-bind.py`, `real_recovery_profile.py` | plan fixture equality, profile mismatches, token mode/length, fake HTTP full apply sequence, real Core apply | **PASS** (plan + apply) |
| `provision` | `factory-e2e provision --check/--apply` | `real-recovery-provision.sh` | fake-Podman sequence: bundles before Core, digest guard, row copy after migration, unmigrated DB abort; real check against disposable synthetic volumes | **check PASS**; apply **NOT_TESTED** (requires credential-copy authorization) |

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
- Rust: `cargo test -p xtask --bin factory-e2e --locked` → **51 passed**
- Rust: `cargo clippy -p xtask --all-targets --locked -- -D warnings` → **PASS**
- Python parity: 5 tests → **PASS**
- Python harness suite: `python3 -m unittest discover -s scripts/e2e/tests -p "test_*.py"` → **308 passed, 11 skipped**
- Podman adapter: `cargo test -p factory-native --lib --locked podman_adapter::tests` → **17 passed**
- Runtime broker libpod-info test: **1 passed**

## Real Compose validation

Environment: canonical dev image, host rootless Podman 6.1.4, candidate project
`software-factory-e2e-rustcut-20261125`, port `18991`, run directory
`/var/tmp/factory-e2e/rustcut-20261125`, `--github fake`, fixture provider, no
paid inference. The reviewed Podman fix (`84917fe4` + `5d0e9f9b`) is applied as
`1a402773` + `d2bb69f7`.

1. `prebuild` built all 15 candidate-built services and wrote
   `factory-e2e-prebuild-v1` bound to the exact SHA/tree. **PASS**.
2. `start --no-build` on the first project failed at `runtime` before the fix
   was applied. Durable failure capture and the rootful/libpod identity were
   recorded; the stack was removed with `down -v`. This is retained as
   provenance, not as the current result.
3. After the fix, `start --no-build` reached Core, `runtime`, `supervisor`,
   `worker`, Git and Model readiness. **PASS**.
4. `snapshot` exported the exact 28 declared volumes under mode `0700`/
   `0600` and wrote a validated index. **PASS**.
5. `cleanup` removed containers/volumes and kept the run directory and
   diagnostics. **PASS**.
6. `prepare` + `start` (build) recreated the stack from the same candidate and
   reached the same readiness boundaries. **PASS** (repeatability).
7. `bind --apply` against the disposable healthy Core with a real `0600`
   token created/validated the project, canonical execution profile and grant;
   the interface was written atomically with mode `0600`. **PASS**.
8. `start --restore` re-imported the snapshot and started the stack, but
   `supervisor` rejected the restored `factory-supervisor-state` volume:
   `Supervisor directory must be owned by this user`. The archive preserves
   `10001/10001`, while rootless `podman volume import` flattens the volume to
   `0:0`. **BLOCKED**; see the restore capture.
9. `provision --check` refused the installed `software-factory` source while
   its Core was running (correct fail-closed; no source volume touched), then
   passed against a separate disposable synthetic source volume containing one
   `opencode-go` row and a 64-hex `master.key`. **PASS** for `--check`.
   `--apply` remains `NOT_TESTED`: it needs a separate credential-copy
   authorization and a quiescent disposable source.

Core `/health` and `/core-api/health` both returned
`{"healthy":true,...}` with the environment builder `READY`. `runtime` and
`supervisor` were `running/healthy`.

## Evidence

- `identity-facts-evidence-20261119/round-20261125-deepseek/automation-cutover-20261125-green-evidence.log`
- `identity-facts-evidence-20261119/round-20261125-deepseek/automation-cutover-20261125-failure-capture.log`
- `identity-facts-evidence-20261119/round-20261125-deepseek/automation-cutover-20261125-runtime-engine-identity.log`
- `identity-facts-evidence-20261119/round-20261125-deepseek/automation-cutover-20261125-restore-failure.log`
- `/var/tmp/factory-e2e/rustcut-20261125/` (state, prebuilt binding, snapshots,
  diagnostics, interface)

## What remains before cutover

1. Fix or explicitly accept rootless volume-import ownership flattening for
   `restore`; re-run `start --restore` and prove `supervisor` healthy.
2. Run `provision --check` against a quiescent disposable source and
   `provision --apply` under a separate credential-copy authorization.
3. Run the remaining canonical stages against the healthy Rust-started stack
   (`enroll`, `import`, `freeze`, `delegate`, `settings`, `intake`, `assess`,
   `approve`, `gate`, `restart`, `summary`) through the existing shadow
   coordinator and compare with Python.
4. Only then propose changing `.github/workflows/compose-e2e.yml`, retiring the
   Python runner and deleting the shim. **This slice does not do that.**

`recovery execute` remains blocked: it requires a fresh owner authorization
envelope for paid inference and the Core database reconciliation path. The
deterministic plan/verdict contract is ported and tested; live recovery is
`NOT_TESTED` and must not be reported as a pass.
