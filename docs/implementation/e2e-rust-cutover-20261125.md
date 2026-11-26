# Rust E2E cutover slice — 2026-11-25

**Status:** placement **APPROVED_WITH_CONDITIONS (fixture subset, R1–R9)**.
The conditions are implemented and the host evidence is regenerated at the
final SHA. `start`, `start --restore`, `bind --apply`, `snapshot` and `cleanup`
passed on a fresh disposable Compose project; `provision --check` passed
against a synthetic disposable source. `provision --apply` and live recovery
remain **BLOCKED**. Python remains canonical; no CI or product runtime change
is included.

## Candidate

- Worktree branch: `factory/automation-cutover-20261125`
- Base: `97ab9440c9d56bda77bd4306a6e660c08a529aae`
- Slice commits include `2179f94c`, `7b9da311`, `f039b901`, `521d11fa`,
  `3c3f7977`, `c5fcfddf`, `1a402773` (reviewed Podman `84917fe4`),
  `d2bb69f7` (reviewed `5d0e9f9b`), `34a7d4da`, `b1a6e539`, `a9546174`,
  `882bd05b`, `3e1da953` (restore ownership), and `a9742902` (placement/safety
  review repairs). The final commit SHA is reported by the delivery message.
- Rust target: `xtask` binary `factory-e2e` (`xtask/src/bin/factory-e2e.rs`,
  `xtask/src/e2e_harness/`).

## What was ported

| Area | Rust owner | Parity reference | Tests | Status |
|---|---|---|---|---|
| `start` | `factory-e2e start` | `compose_intake.start` + `common.wait_*` | ownership-before-down, root/run-root checks, one-shot/readiness, durable failure capture | **PASS** (including `--restore`) |
| `common` | `init-run/prepare/snapshot/restore/manifest/diagnostics/cleanup` | `common.py` | marker JSON+legacy, state truthiness, confinement, snapshot index/symlink, null-volume parsing, stop/down failure, manifest PASS/PARTIAL, default `scenariosRan`, credential classification including codex-home/auth volumes, tar extraction | **PASS** |
| `recovery` | `recovery plan/classify/checks` | `real_recovery.plan_document`, `classify_*`, barriers, authorization/environment binding, contract checks | live Python verdict + evidence equality for six cases | **IMPLEMENTED (pure)**; `execute` **BLOCKED** |
| `bind` | `bind --plan/--apply` | `real-recovery-bind.py`, `real_recovery_profile.py` | plan parity, token file type/owner/size, fake HTTP apply, POST then GET detail, real Core apply | **PASS** (POST→GET) |
| `provision` | `provision --check/--apply` | `real-recovery-provision.sh` | fake sequence, synthetic check, ack required, token create_new/O_NOFOLLOW/0600 | **check PASS**; apply **NOT_TESTED** |

The Rust API client only accepts plain HTTP to the documented Compose/loopback
hosts; it never follows redirects, caps a response at 1 MiB before/during parse,
exposes only a bounded status/code, and takes a token from
`FACTORY_OPERATOR_TOKEN` or an owned `0600` regular file, never argv. No
token-bearing type derives `Debug`; standalone `Bearer` values are redacted.

## Safety repairs in this slice

- Every host-mutating command (`start`, `prepare`, `prebuild`, `snapshot`,
  `restore`, `manifest`, `diagnostics`, `cleanup`) rejects root, requires the run
  directory under `FACTORY_E2E_ROOT`, and requires the matching `run.json`
  marker. `restore` cannot `down -v` without it.
- `snapshot` checks `stop()` and writes no index on failure.
- `restore` checks `down -v` and aborts before creating/importing volumes; it
  validates the archive's single uid/gid and restores it with a narrow
  `chown -R` container (`--network none`, `--read-only`, cap-drop ALL plus
  CHOWN/DAC_OVERRIDE, only the owned volume). Mixed ownership is refused.
- `bind` reads the profile detail after POST and validates that projection; the
  output and token file are regular, owned, mode 0600. A shared seed channel is
  no longer used for credentials.
- `provision --apply` requires `--acknowledge-credential-copy`; its operator
  token file is `create_new` + `O_NOFOLLOW` + 0600 and never overwritten.
- `--allow-dirty` was removed; a dirty tree cannot start a candidate-bound run.
- `wait_url` has connect/read/write timeouts; readiness `podman exec` uses the
  operation timeout.

## Tests

- `cargo test -p xtask --bin factory-e2e --locked` — **73 passed**
- `cargo clippy -p xtask --all-targets --locked -- -D warnings` — **PASS**
- `cargo fmt --all -- --check` — **PASS**
- Python harness — **308 passed, 11 skipped**
- Rust↔Python parity — **5 passed**, including live Python verdicts/evidence and
  default `scenariosRan`
- Podman adapter — **17 passed**; runtime-broker libpod-info — **1 passed**

## Review conditions

| Condition | Status |
|---|---|
| C1 `provision --apply` blocked; acknowledgement is not authorization | **GREEN** (CLI-blocked) |
| C2 no default `software-factory_*` source; disposable source only | **GREEN** |
| C3 credential helper containers hardened (`--network none`, cap-drop ALL, no-new-privileges, read-only, fixed entrypoint) | **GREEN** |
| C4 snapshot/restore credential classification; cleanup snapshot policy | **GREEN** |
| C5 provision/restore partial rollback by exact name | **GREEN** |
| C6 `bind --project-id` rejected; repository-created project only | **GREEN** |
| C7 token file/env conflict rejected; core-only host allowlist | **GREEN** |
| C8 9 recovery projects / 43 volumes inventoried, not deleted | **GREEN at inventory time**; absent at final check, no deletion command from this lane |
| C9 provision volumes labelled/verified before rollback | **GREEN** |
| C10 `start` aborts on failed `down -v` | **GREEN** |
| C11 diagnostics redacted and 0600 | **GREEN** |
| C12 `--allow-dirty` removed | **GREEN** |
| C13 project/run-root validation and mounted-volume quiescence | **GREEN** |
| C14 host environment scrub and pinned tool image | **GREEN** |
| C15 placement template/decision and ownership map | **GREEN** |
| C16 regenerate host evidence at final SHA | **GREEN** |

### Final placement conditions (R1–R9)

| Condition | Status |
|---|---|
| R1 missing `containsCredentials` is sensitive; snapshot credential ack; cleanup keeps snapshots on failed down | **GREEN** |
| R2 diagnostics stdout/stderr/logs redacted and 0600 | **GREEN** |
| R3 product-like `software-factory-*`/`_` and `*-uat*` rejected; bind repository fixture/confirmation | **GREEN** |
| R4 recovery volume inventory untouched: 9 projects/43 volumes, 640 `master.key`, Owner decision | **GREEN at inventory time**; absent at final check, no deletion command from this lane |
| R5 provision rollback removes operator token and checks master.key/token | **GREEN (latent; apply blocked)** |
| R6 bind project-id rejected; fixture repository or explicit disposable confirmation | **GREEN** |
| R7 provision volumes labelled/verified by exact name before rollback | **GREEN (latent; apply blocked)** |
| R8 placement header/table/map aligned to APPROVED_WITH_CONDITIONS | **GREEN** |
| R9 final evidence README and fmt/clippy in the gate log | **GREEN** |

## Author-run real Compose evidence (pre-review repairs)

Project `software-factory-e2e-rustcut-20261125`, port `18991`, fixture,
`--github fake`, no paid inference. No UAT port/project was touched.

- `prebuild` bound 15 services to exact SHA/tree: **PASS**
- `start --no-build` and a repeat `start`: **PASS**
- runtime/supervisor `running/healthy`; Core `/health` and `/core-api/health`
  healthy: **PASS**
- `snapshot`: **PASS**; `cleanup`: **PASS**
- `bind --apply` real Core: **PASS** at that candidate (interface 0600)
- `provision --check` synthetic disposable source: **PASS**
- `start --restore` with the final tar extraction: **PASS**; `runtime` and
  `supervisor` are `running/healthy`. The restore validates each tar, extracts
  with `tar --same-owner --preserve-permissions`, aligns the volume root with
  the first archive owner, and accepts only mode-only `tar --compare`
  differences. Mixed ownership inside `factory-engine` is preserved; an empty
  `factory-provider-sessions` archive keeps the default root owner.
- `provision --apply`: **NOT_TESTED** (credential-copy authorization).
- `recovery execute`: **BLOCKED** (paid-inference authorization and Core DB
  reconciliation).

## Evidence

- `identity-facts-evidence-20261119/round-20261125-deepseek/automation-cutover-20261125-green-evidence.log`
- `.../automation-cutover-20261125-failure-capture.log`
- `.../automation-cutover-20261125-runtime-engine-identity.log`
- `.../automation-cutover-20261125-restore-failure.log`
- `.../artifacts/` with SHA/tree/dirty headers and per-test logs.
- Shared copy under
  `/home/james/.local/share/software-factory/identity-facts-evidence-20261119/round-20261125-deepseek/`.

## What remains before cutover

1. Placement reviewer approves the full host command/credential inventory in
   [e2e-rust-launcher-placement.md](e2e-rust-launcher-placement.md).
2. Re-run `start --restore` after `3e1da953`; require `supervisor` healthy and
   capture SHA-bound evidence.
3. Re-run `bind --apply` with the POST→GET repair and a clean log.
4. Run the remaining canonical stages (`enroll`, `import`, `freeze`, `delegate`,
   `settings`, `intake`, `assess`, `approve`, `gate`, `restart`, `summary`)
   against the Rust-started stack and compare with Python.
5. Only then change `.github/workflows/compose-e2e.yml`, retire Python and
   delete the shim. **This slice does none of that.**

`recovery execute` remains blocked: it requires a fresh owner authorization
envelope for paid inference and the Core database reconciliation path. The
deterministic plan/verdict contract is ported and tested; live recovery is
`NOT_TESTED` and must not be reported as a pass.
