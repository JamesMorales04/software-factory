# Stage-addressed quality harness

**Status:** implemented development/test infrastructure. It is not part of the
installed Factory runtime, not independent acceptance and not a security
certification. `TRUSTED_LOCAL` remains broad-access and is never described as
isolated.

## Purpose

Make the full-flow Compose journey cheap to re-run, resumable after a late
failure, explicit about non-deterministic boundaries and useful as evidence
without a paid model call.

## Commands

```sh
python3 scripts/e2e/scenario.py --list
python3 scripts/e2e/scenario.py --doctor
python3 scripts/e2e/scenario.py --from prepare --to gate --keep
python3 scripts/e2e/scenario.py --from gate --to summary \
  --run-dir /var/tmp/factory-e2e/<run-id>
python3 scripts/e2e/scenario.py --provider cassette \
  --cassette scripts/fixtures/<recorded>.json
```

The canonical developer command is `cargo xtask e2e scenario -- <args>`. The
host-only Compose CI lane invokes the same authoritative Python runner directly
as `python3 scripts/e2e/scenario.py` because that workflow does not install a
Rust toolchain. The `scripts/compose-e2e.sh` compatibility wrapper is retained
as a thin delegating shim; there is no second scenario implementation.

> **2026-11-25 Rust parity slice:** `factory-e2e` now owns host-side
> `start`, `prepare`, `init-run`, `snapshot`, `restore`, `manifest`,
> `diagnostics`, `cleanup`, `bind`, `provision` and the pure `recovery`
> plan/verdict contracts. Python remains canonical; CI is unchanged. A real
> disposable Compose project passed `start` and `start --restore` with healthy
> runtime/supervisor, plus `bind --apply`, `snapshot`, `cleanup` and a synthetic
> `provision --check`. Restore uses tar extraction with ownership preservation;
> placement conditions C1–C16 and final fixture conditions R1–R9 are
> implemented. `provision --apply` and live recovery remain unauthorized. See
> [e2e-rust-cutover-20261125.md](../implementation/e2e-rust-cutover-20261125.md)
> for the parity matrix, evidence and exact remaining steps. Do not delete the
> Python runner until that matrix is green and a real stack starts healthy.

`--provider fixture` is the default and uses the deterministic local model
fixture. `--provider cassette` validates a provider cassette and mounts it as
the model fixture's replay input; a request whose canonical body digest does not
match a recorded turn fails closed. `toolCalls` in a cassette is advisory
trajectory metadata; it is not executed and is not proof that a tool ran.
`--provider real` is rejected: a real provider run requires a fresh owner
authorization envelope and is not part of this harness. `--github fake` is the
only supported GitHub mode; Core-owned real delivery is a separate authorized
lane.

The runner does not execute the real-Chromium Office journey. Run
`cargo xtask e2e office` separately in the canonical containerized development
environment; the scenario runner must not start candidate build/browser code
with the host environment. A run directory contains a `run.json` ownership
marker; cleanup/`--fresh` refuse an unowned directory. `--allow-dirty` permits a
diagnostic run but dirty provenance is sticky for the logical run and the
manifest/summary are `PARTIAL`, never `PASS`. A clean resume of a dirty run
cannot turn earlier evidence into `PASS`; use a fresh run directory.

## Stages

| Stage | Responsibility |
|---|---|
| `prepare` | disposable Git fixture, model context/cassette, run layout |
| `start` | Compose build/start and all readiness boundaries |
| `enroll` | first-run owner enrollment and Worker registration |
| `import` | import the Git project and freeze project config |
| `freeze` | freeze the Action and functional/negative checks |
| `delegate` | bounded owner delegation |
| `settings` | deterministic gateway, execution profile, project policy |
| `intake` | create the unified intake request and model context |
| `assess` | Lead assessment and frozen plan hash |
| `approve` | approve the exact plan and bind the Campaign |
| `gate` | candidate, independent receipts and deterministic Gate |
| `restart` | restart without volumes and verify persistence |
| `summary` | candidate-bound summary |

A selection that stops before `summary` is `PARTIAL`, never `PASS`. A missing
tool, unknown provider outcome or missing authorization is `BLOCKED`/
`NOT_TESTED`, never a silent pass.

## State and artifacts

- Run directory: `--run-dir` under `FACTORY_E2E_ROOT` (default
  `/var/tmp/factory-e2e`) or `/var/tmp/factory-e2e/<run-id>`.
- State: `<run-dir>/state.json`; resuming requires the prior identities.
- Artifacts: `--artifacts` or `target/qh/<run-id>`.
- `manifest.json` records candidate/base SHA, stages, results, artifacts,
  cassette/scenario digests, cleanup outcome, `paidInference:false`,
  `TRUSTED_LOCAL`, `isolated:false`, `certified:false` and limitations. A
  failed cleanup makes the run `FAIL`.
- `logs/commands.log` contains every Compose command and its exit status.
- `diagnostics/` contains Compose/Podman state, service log tails and the latest
  Core projections. Secrets and raw prompts are not intentionally written.
- `--snapshot` exports Compose volumes and an index; `--restore` imports them
  before `start`. The index is validated for project, duplicate/unexpected
  volume names and archive confinement before any destructive step; foreign
  volume ownership is preflighted before `down -v`. Snapshot/restore is best-effort and
  must be verified; it is not a backup certification. Snapshots contain
  disposable E2E configuration/credentials and are written with private
  permissions; do not publish them.

## Multi-agent execution

OpenCode role definitions in `.opencode/agents/qh-*.md` cover the orchestrator
and DeepSeek implementers only. The review fleet is **Codex** with
`codex/gpt-6-luna`; it is documented in
[codex-review-fleet.md](codex-review-fleet.md). Do not use an OpenCode subagent
with a Luna model ID as a substitute for a Codex reviewer. These are
development-time agents, not Factory runtime agents and not authority grants.

Codex `auto` mode is workspace-write, not a read-only boundary; the reviewer
works in a disposable workspace and the orchestrator verifies the diff. The
Factory independent Verifier, reviewers and Quality Gate remain authoritative.

## Determinism rules

1. Project, port, volumes, temp dirs, Git fixture and browser profile are unique
   per run. The shared `software-factory` project is refused.
2. Fixed model fixture; no paid inference; no GitHub contact.
3. Typed JSON assertions, not `grep` over a projection.
4. Every wait has a deadline. A hang is a failure.
5. New/changed Playwright specs run 20 times and fail on flaky results.
6. A test that passes only on retry is a failure, not a pass.
7. Cleanup is owner-scoped; a failed run is not deleted before diagnostics.
8. The exact candidate SHA and the exact commands are recorded.

## MCP boundary

The harness and the development agent may use Playwright MCP, Chrome DevTools
MCP or Context7 as authoring/diagnostic aids. The Factory runtime does not expose
raw MCP servers to Worker, Reviewer or Verifier. A capability that a runtime
agent genuinely needs is added as a typed, Core-authorized tool in the compiled
tool pack; MCP may be an implementation detail behind that tool, never a second
authority path. Reviewers and verifiers use the frozen candidate, checks and
evidence, not live exploratory tools.

## Local/CI lanes

```sh
bash scripts/ci/quality-harness.sh       # Python runner + Office checks
QUALITY_HARNESS_SKIP_BROWSER=1 bash scripts/ci/quality-harness.sh
bash scripts/ci/dependency-policy.sh     # licenses/bans/sources, no advisories
bash scripts/ci/semgrep.sh               # narrow security rules
bash scripts/ci/mutation-sample.sh       # PR-scoped mutation sample
```

Candidate self-test uses a read-only export of the exact git object, a stripped
environment, and cargo targets outside the candidate. It is explicitly **not**
independent verification or acceptance and it is not isolation:

```sh
scripts/ci/verify-candidate.sh <sha> --office
scripts/ci/verify-candidate.sh <sha> --skip-native --office   # PARTIAL, exit 3
```

Limits recorded by the script: the host Rust/Cargo toolchain and cache paths
(`RUSTUP_HOME`, `CARGO_HOME`, `PATH`) remain available for the diagnostic and
the script prints the resolved tool binaries, versions and SHA-256 hashes. With
`--office`, it copies the exported `office/` tree into the disposable work area
and runs `npm ci` there; it never links or reuses the host `office/node_modules`
and prints the toolchain, `package-lock.json`, `node_modules/.package-lock.json`
and installed `node_modules` tree hashes. Use the canonical containerized
development lanes for toolchain-isolated evidence.

The script is development infrastructure, not isolation or acceptance. Only
the full native + Office invocation is `SELF_TEST_PASS`; a skipped lane is
`SELF_TEST_PARTIAL` with exit 3. It does not run the Compose stack, a paid
provider or the `test:a11y` server lane. The independent Factory Verifier,
reviewers and Quality Gate remain authoritative.

`cargo audit` remains unsuppressed. `RUSTSEC-2026-0459` is resolved by the
vendored `sqlx-sqlite` manifest patch selecting `libsqlite3-sys` 0.39.1;
`cargo-deny` advisories are still not enabled because `cargo audit` owns that
gate.

## Evidence template

```text
Candidate:  <SHA>
Scenario:   <name and selected stages>
Result:     PASS / PARTIAL / FAIL / BLOCKED
Provider:   fixture / cassette (never "real" without an envelope)
Browser:    none / chromium
Commands:   <exact commands>
Artifacts:  <manifest, logs, diagnostics, snapshots>
Negatives:  <invalid resume, bad cassette, missing tool, timeout>
Limitations:<NOT_TESTED / TRUSTED_LOCAL / no isolation claim>
```

## Timeouts, builds and image binding

The runner separates three semantics deliberately; none of them is a
productivity cap:

| Flag | Default | Applies to |
|---|---|---|
| `--operation-timeout` | `120` | one short tool operation with an observable contract (inspect/query) |
| `--readiness-timeout` | none | optional explicit deadline for a readiness wait; omitted means wait with heartbeat and explicit cancellation |
| `--run-timeout` | none | optional explicit total cap for the whole run; omitted means no total cap |

There is no global `--timeout`. A silent process is **not** treated as
no-progress: heartbeats record `activity=undetermined`, and only an explicit
operation/run deadline or operator cancellation terminates our own process
group (`SIGTERM`, then `SIGKILL`), reaping children.

`start` builds **sequentially, one service at a time** (no `up --build` fan-out).
It writes per-service durable logs and `run/prebuilt.json` with the exact
`candidateSha`, `candidateTree`, built service list and image ids. `up -d
--no-build` is accepted only when that record matches the current clean
candidate and every built image id; image-only Compose services (for example
`python:3.12-alpine`) are resolved upstream by Compose and recorded separately,
never claimed as candidate-built. A dirty worktree is refused for build
binding: HEAD alone does not identify compiled source. `--allow-dirty` remains
diagnostic-only; any stage that builds or starts with `--no-build` requires a
clean, bound candidate. Machine parsers consume the complete durable stdout
stream, never the presentation tail.

## Final evidence capture (before any cleanup)

Every terminal path (success, stage failure, operator cancellation) runs a
best-effort capture **before** `compose down -v`: per-container logs, inspect
(State/ExitCode/OOMKilled/Memory/PidsLimit/CgroupPath), stats memory/cpu, and —
when the cgroup is readable — `memory.events`, `memory.peak`, `memory.max` and
`memory.current`; plus core health, model-call purpose/state, fixture counters
and the intake projection. Artifacts go to `<artifacts>/final-capture/` with
`capture.json` listing `CAPTURED` or `NOT_CAPTURED` plus the reason. Free text is
redacted; cookies, credentials and prompt bodies are never written.

A capture error is logged and never hides the original run error or the
cancellation; cleanup still runs and the scenario returns its original result.
Missing permissions, an absent cgroup or an unavailable endpoint are recorded
as `NOT_CAPTURED` rather than blocking cleanup. The capture uses only bounded,
existing Podman/API operations; it adds no global run deadline and no separate
supervisor framework. `tests/test_final_capture.py` pins capture→cleanup order
on success, capture failure, cancellation and cleanup failure with a fake
adapter.
