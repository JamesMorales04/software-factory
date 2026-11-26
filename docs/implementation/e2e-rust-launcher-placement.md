# E2E Rust launcher placement assessment

**Status:** proposed first slice; not accepted until Reviewer70 placement review
and container tests pass. **Level:** B — existing host process/control boundary.
**Artifacts:**
- `factory-e2e` host bootstrap, built from `xtask/src/bin/factory-e2e.rs` in the
  development container; optional development/UAT convenience, never a product
  dependency.
- `factory-e2e-core` in-Compose coordinator, built from
  `native/src/bin/e2e_coordinator.rs`; runs on the Compose control network and
  owns HTTP/readiness/JSON assertions only.

## Decision

The host bootstrap is limited to the **existing** host Podman/Compose process
boundary. It owns only three mutating lifecycle commands — `up`, `down`,
`restart-core` — with exact argv, unique project, port and owned run directory.
`status` is read-only diagnostics. It does not embed Podman, mount the Podman
socket into a container, create a privileged coordinator service or add a
second engine.

All HTTP, parse, wait/assert, recovery-check and stage coordination that does not
need the Compose CLI runs in Rust **inside Compose** as `factory-e2e-core`. It
has no Podman/Compose client and no socket. Builds, tests, checks and untrusted
execution remain inside the existing Compose topology.

## Responsibility split

| Responsibility | Owner |
|---|---|
| Host Compose lifecycle `up`/`down`/`restart-core` and owned resources | `factory-e2e` trusted bootstrap |
| HTTP readiness, JSON paths, bounded waits/assertions, recovery checks | `factory-e2e-core` inside Compose |
| Stage assertions and independent oracles | Existing Python tests/stage code |
| Product runtime and installed lifecycle | Compose / `factory` CLI, never xtask |
| Untrusted execution | Compose/Worker/broker topology, unchanged |

## Trust and authority

- The binary runs with the invoking developer/CI user's Podman authority. It
  does not elevate or widen that authority.
- It never exposes a Podman socket to a container and never runs a privileged
  coordinator container.
- It refuses the shared `software-factory` project, reserved ports 8893/18893
  and unowned run directories.
- It does not grant Core authority, budgets, quality acceptance or provider
  credentials. It is not a product dependency.
- Python stage assertions remain independent; the launcher does not replace
  them with its own oracle.

## Lifecycle and cleanup

The host bootstrap exposes exactly three mutating predefined commands; there is
no general RPC surface:

1. `up` — writes `run.json` with project, port and creation time, then starts
   Compose and waits for readiness.
2. `down` — stops the owned project with `down -v` and removes the run
   directory only when its ownership marker matches.
3. `restart-core` — restarts only the existing `core` service and waits for
   readiness; no arbitrary service or container selection.

There is no arbitrary host command/oracle runner. `status` is read-only and
project-scoped. A panic/kill between `up` and `down` leaves an owned run
directory visible for reconciliation; no blind deletion occurs. `down` refuses
to act unless the ownership marker matches project and port before `down -v`.

## Resources and bounds

- One disposable Compose project per run.
- One loopback Core port, readiness bounded to 120 seconds.
- No host network mode, host socket, privileged mode or extra engine.
- No provider/model call in the launcher; fixture mode only for deterministic
  runs.

## Cutover and rollback

1. Build `factory-e2e` in the dev container.
2. Run container tests for argument validation, ownership and `doctor`.
3. Reviewer70 approves this placement and the host-bootstrap scope.
4. Run a disposable `up`/`status`/`down` smoke on the host with an existing
   image and a unique project; no full suite.
5. Update the trusted CI/developer entrypoint only after 1–4 pass.
6. Roll back by keeping the existing Python launcher until the Rust artifact
   passes; no production path changes in this slice.

## Explicit non-goals

- No privileged coordinator service.
- No Podman socket in the dev container.
- No new container engine.
- No host Rust/Cargo requirement.
- No installed-product dependency on `xtask` or `factory-e2e`.
- No weakening of Python oracles, quality policy or protected negatives.

## Stage ownership at this checkpoint

Rust-owned:

- host Compose lifecycle `up`/`down`/`restart-core`/read-only `status`;
- project/port/run-root ownership and scoped cleanup;
- inclusive stage planning (`factory-e2e plan --from ... --to ...`);
- in-Compose readiness (`health`), dotted JSON checks (`get`/`wait`);
- in-Compose provider-cassette shape/redaction validation (`cassette`).

Rust `prepare`, `import`, `enroll`, `freeze`, `delegate`, `settings`, `intake`,
`assess`, `approve`, `gate`, `restart` and `summary` are **shadow/diagnostic**
only, not canonical owners. `start` remains the host bootstrap `up` lifecycle
with only partial stage-readiness parity.
Python `compose_intake.py` remains the canonical stage implementation until an
atomic cutover runs the same Core-authenticated operations and retires the
Python stage in the same change. Rust `summary` never reports Quality Gate
acceptance from editable `state.json`; it emits `PARTIAL` with
`acceptance: DIAGNOSTIC_ONLY_NOT_QUALITY_GATE`.

The Rust API client is reusable and bounded: every JSON read, including
`get`/`wait`/`import`, caps at 1 MiB before and during parsing; errors expose
only status and an uppercase bounded code, never raw bodies; mutating calls
require a non-empty operator token from `FACTORY_OPERATOR_TOKEN` or a file with
exact mode `0600`, never argv; unknown flags such as `--bearer` fail closed;
project ids are validated before path interpolation; timeout values must be
1..=3600 and import defaults to 60 s. Enrollment uses the existing trusted boundary: the host bootstrap runs the fixed
Compose argv `exec -T core /usr/local/bin/factory-core issue-bootstrap-code`,
captures stdout in a pipe, and writes it only to `run-dir/bootstrap-code` with
`create_new` + `O_NOFOLLOW` + mode `0600` from creation; the code is never
logged or passed through argv. `factory-e2e-core enroll --code-file` confines
the path to the owned `<run-dir>/bootstrap-code`, rejects symlinks/foreign
owners/non-0600/oversized files, opens with `O_NOFOLLOW`, and unlinks only the
opened inode after a successful bootstrap verification via the owned parent
directory fd. The file is left in place on POST failure for controlled retry.
Source tests cover symlink rejection, wrong mode, outside path and inode-bound
unlink; they execute in the Cargo lane (23 coordinator tests at `b1a29c1b`). No
new secret mount, service or authority is introduced. `start` remains the host
`up` lifecycle with partial readiness parity.

Test-support admission calls fail unless
the process is explicitly identified as fixture mode through
`FACTORY_E2E_PROVIDER=fixture` or `FACTORY_PROVIDER_KIND=fixture`. This is a
Rust-shadow client-side marker only and is **not proof** that a remote Core or
Worker is actually in fixture mode; the real boundary remains the Core
`test-support` build plus bearer authorization, and runtime fixture binding
must be verified separately. The Python canonical path is not changed by this
guard. Freeze/delegate also require fixture mode and
freeze requires `project_id`, `project_base_commit` and
`project_config_hash` before network. Delegate expiry is RFC3339 with
microseconds. Timeout errors are reported as `TIMEOUT`, not generic `failed`;
state-write mock coverage is green. Source HTTP mock tests cover success, authorization header, 401 code-only
errors, oversized/chunked response rejection, token-before-network, redirect
non-follow, timeout, discriminating import state-write and PUT-failure
immutability; they execute with the coordinator test binary.

The runtime service mounts the repository and target read-only, runs as the
explicit non-root dev UID/GID and has no arbitrary host mount. The host
bootstrap derives `DEV_UID`/`DEV_GID` from the invoking host's effective ids,
rejects any preset value that differs, and never runs `chown`, root or an
arbitrary identity mapping. The container default `1000` is not assumed on a
host with different ids. Shadow
`prepare`/`summary` use the same scoped `FACTORY_E2E_RUN_DIR` mount as the
Git/model fixtures (`/run/git/server`, `/run/model`), so a container-prepared
layout feeds the fixtures rather than a separate named volume. The stage
service mounts only that run root read-write; the repository and target remain
read-only.

Still Python-owned independent oracles:

- stage bodies in `scripts/e2e/compose_intake.py` for start, enroll, import,
  freeze, delegate, settings, intake, assess, approve, gate and restart;
- `scripts/e2e/common.py` recovery/manifest/HTTP helpers used by those stage
  oracles;
- real-recovery, bind and provisioning checks under `scripts/e2e/`;
- Python unit/integration tests.

No Python bridge is used by the Rust bootstrap or coordinator. Python stage
tests remain independent and are not replaced by string wrappers.

## One-shot in-Compose invocation

`compose.e2e.yaml` defines the `e2e-core` profile service on
`factory-control`. It runs the artifact `/target/debug/factory-e2e-core` from
the existing dev image/target volume; it is one-shot, `read_only`, `cap_drop:
ALL`, `no-new-privileges`, no socket and no persistent service. Example:

```sh
FACTORY_E2E_RUN_DIR=/var/tmp/factory-e2e/<run-id> \
podman compose --profile e2e-core -f compose.yaml -f compose.e2e.yaml -f compose.dev.yaml \
  run --rm --no-deps e2e-core health --url http://core-control:8765
```

Stage bodies that write `prepare`/`summary` use the separate `e2e-core-stage`
profile and the scoped `FACTORY_E2E_RUN_DIR:/run:rw` mount shared with the Git
and model fixtures; the repository and target mounts remain read-only. There is
no arbitrary host mount:

```sh
FACTORY_E2E_RUN_DIR=/var/tmp/factory-e2e/<run-id> \
podman compose --profile e2e-core-stage \
  -f compose.yaml -f compose.e2e.yaml -f compose.dev.yaml \
  run --rm --no-deps e2e-core-stage
```

The image ID/digest and artifact SHA-256 must be recorded with the invocation.
The dev image/artifact is built in the development container; no host
toolchain is required. `podman compose config --profile e2e-core` validates the
service on `factory-control`, `read_only: true`, `cap_drop: ALL`,
`no-new-privileges` and no socket. The actual one-shot `run` is still pending a
Cargo/free-lane build of the artifact.

## Container test evidence

At source `b1a29c1b` (tree `cd59780a`), compiled and unit-tested in the
canonical dev container with `CARGO_TARGET_DIR=/target/automation`:

- `cargo test -p xtask --bin factory-e2e --locked`: **7 passed**; fmt/clippy PASS.
- `cargo test -p factory-native --features test-support --bin factory-e2e-core
  --locked`: **23 passed**; fmt/clippy PASS.
- Status: `COMPILED_NOT_HOST_EXECUTED`.

Logs are in the round evidence directory
(`automation-gates-isolated-b1a29c1b-20261125T172556Z.log`). No host bootstrap
was executed. Host execution remains pending Reviewer70.

The post-review repair commit adds fixture-mode guards for
`enroll`/`settings`/`intake`/`assess`/`approve`, run-root containment before
`down -v`, `up`, `restart-core` and `bootstrap-code`, root refusal on every
lifecycle command, and receipt binding through the real `commit_sha` receipt
field with a mock gate-plus-summary test (coordinator suite is 23). The final
SHA-bound log is authoritative for counts. `podman compose config` without
`FACTORY_E2E_RUN_DIR` fails fast by design; the UAT scripts export it.

## Open H requirement

Executing a new host launcher requires Reviewer70 placement approval and
container tests. This document is the assessment, not the approval. No host
execution is claimed before that review.

## 2026-11-25 parity slice

The first Rust host-side parity slice is implemented on
`factory/automation-cutover-20261125` (base `97ab9440`):

- `factory-e2e start` performs ownership validation before `down -v`, exact
  `DEV_UID`/`DEV_GID`, candidate-bound sequential prebuild (or verified
  `--no-build`), the four one-shot prerequisites, Core container identity,
  host `/health` and `/core-api/health`, Supervisor/Runtime/Git/Model readiness
  from inside Core, and the builder-readiness record.
- `factory-e2e prepare/init-run/snapshot/restore/manifest/diagnostics/cleanup`
  port the common host helpers with run-root confinement, symlink refusal,
  snapshot index validation and candidate-bound manifest rules.
- `factory-e2e bind` ports the plan/apply binding with an allowlisted plain-HTTP
  client, no redirects, a 1 MiB response cap, private token files and an
  atomic `0600` interface.
- `factory-e2e provision` ports the narrow credential-copy sequence with fixed
  argv, fake-Podman sequence tests and no secret printing.
- `factory-e2e recovery` ports the deterministic P1-P4 plan, barriers,
  quiescence, authorization/environment binding and verdicts. Live execution
  still requires paid inference and Core database reconciliation and remains
  `BLOCKED`.

The real `start` run is **PASS** after cherry-picking the reviewed Podman fix
(`84917fe4` + `5d0e9f9b`): `runtime` and `supervisor` are `running/healthy`,
Core `/health` and `/core-api/health` are healthy, and a second clean start
passed. `snapshot` and the standalone cleanup passed; `bind --apply` against the
disposable Core passed with a real `0600` operator token. `restore` is
**BLOCKED** by rootless `podman volume import` flattening the supervisor state
volume to `0:0` while the archive preserves `10001/10001`.
`provision --check` refused the running installed source and then passed
against a separate disposable synthetic source volume; `provision --apply` is
`NOT_TESTED` pending credential-copy authorization. Python remains canonical
and CI is unchanged. See
[e2e-rust-cutover-20261125.md](e2e-rust-cutover-20261125.md).
