# E2E Rust launcher placement assessment

**Status:** Level B host-process parity slice for the fixture subset;
**placement APPROVED_WITH_CONDITIONS (R1–R9)**. The conditions are implemented
and the host evidence was regenerated; independent re-review of the final SHA
is required before cutover. Python remains the canonical runner and CI is
unchanged.

## Artifacts

- `factory-e2e` host bootstrap, built from `xtask/src/bin/factory-e2e.rs` and
  `xtask/src/e2e_harness/` in the development container. Development/UAT
  convenience only; never a product dependency.
- `factory-e2e-core` in-Compose coordinator, built from
  `native/src/bin/e2e_coordinator.rs`; runs on the Compose control network and
  owns HTTP/readiness/JSON assertions only.

## Why this is still a host process

`start`, `prebuild`, `snapshot`, `restore` and `cleanup` must invoke the host's
existing rootless Podman/Compose process boundary and read/write the owned
run-directory/volume snapshots. Putting them inside Compose would require a host
socket, a privileged coordinator or a second engine, all forbidden by ADR-0024
and ADR-0025. `bind` and `provision` are operator setup tools for the
real-provider recovery scenario; they do not become product runtime. The pure
`recovery` plan/verdict contracts do not need Compose and are host-side only
because they share the same artifact/evidence directory; they may move to
`factory-e2e-core` later without weakening a boundary.

## Host command inventory

All mutating commands refuse root, require the run directory to be a strict
child of `FACTORY_E2E_ROOT` (default `/var/tmp/factory-e2e`), and require the
`run.json` ownership marker to match the exact project/port before any
destructive action.

| Command | Mutates | Authority / credentials | Resources and bounds | Tests |
|---|---|---|---|---|
| `init-run` | creates owned run marker | invoking non-root user; no token | run dir under root, mode 0700, marker 0600 | marker JSON + legacy, containment |
| `prepare` | Git fixture/model dirs | invoking non-root user; no token | owned run dir; Git/model under run dir | prepare path + start guards |
| `start` | `down -v`, Compose build/up, readiness | invoking user's Podman; `DEV_UID`/`DEV_GID` must equal effective ids; no token | owned project/port/run; clean tree; operation/readiness/run deadlines; candidate-bound prebuild | ownership-before-down, health waits, real start PASS |
| `prebuild` | candidate images | invoking user's Podman; clean tree | exact SHA/tree binding; per-service logs; no total build deadline unless `--run-timeout` | Compose plan parsing, volume parsing |
| `snapshot` | stops stack, exports volumes | invoking non-root user; no token | index <=16 MiB; archive <=64 GiB; snapshot dir under run dir; stop checked | stop-failure test; real snapshot PASS |
| `restore` | `down -v`, volume create, tar extraction | invoking non-root user; no token; credential snapshot acknowledgement | exact Compose volume set; credential field absent means sensitive; tar validation; `tar --same-owner --preserve-permissions`; root owner alignment; exact-name rollback | foreign/duplicate/traversal/symlink; down-failure; missing credential field; ownership |
| `manifest` | writes manifest | invoking non-root user; no token | owned run; candidate/tree/dirty binding; never PASS when dirty/changed | Python live parity, default `scenariosRan` |
| `diagnostics` | writes diagnostics | invoking non-root user; no token | owned run; bounded stdout/stderr/logs redacted; files mode 0600 | redaction + failure capture |
| `cleanup` | `down -v`, removes known children/snapshots | invoking non-root user; no token | marker required; only git/model/tmp/cookie; snapshots removed only after successful down unless `--keep-snapshots`/`--keep`; failed down keeps snapshots | marker/pass/kept, down failure, symlink refusal |
| `bind` | Core HTTP project/profile/grant | operator token from `FACTORY_OPERATOR_TOKEN` or `0600` regular file, never argv | allowlisted plain HTTP, no redirects, 1 MiB cap, output 0600 | live parity, fake apply, token confinement |
| `provision` | copies encrypted provider row + `master.key` into disposable volumes | invoking non-root user; `--apply` now requires `--acknowledge-credential-copy`; no product token copied | source read-only mounts, fixed argv, `sqlite3` stdin, operator token `create_new`/`O_NOFOLLOW`/0600 | fake sequence, synthetic check PASS, ack/token tests |
| `recovery plan/classify/checks` | none | no token; pure contract | bounded JSON | Python live parity including evidence |
| `recovery execute` | would run paid inference / DB reconciliation | **BLOCKED**; no authorization in this slice | n/a | not run |

The legacy `up`, `down`, `restart-core`, `bootstrap-code` and `status` commands
remain in the same binary. They retain their earlier scope; `down` validates
project/port/run ownership and `bootstrap-code` uses the fixed Compose argv,
`create_new`, `O_NOFOLLOW`, mode 0600 and never logs the code.

## Trust and authority

- The binary runs with the invoking developer/CI user's Podman authority. It
  does not elevate or widen that authority, does not use root, does not chown
  the workspace and does not create a host socket.
- `DEV_UID`/`DEV_GID` are derived from the effective host ids; a preset value
  that differs fails closed.
- It refuses the shared `software-factory` project, reserved ports 8893/18893
  and unowned run directories.
- It does not grant Core authority, budgets, quality acceptance or provider
  credentials. It is not a product dependency.
- Python stage assertions remain independent; the launcher does not replace
  them with its own oracle.

## Tokens and credential treatment

- `bind`: token from `FACTORY_OPERATOR_TOKEN` or a regular `0600` file owned by
  the invoking user, 1..=4096 bytes, no symlink; never argv, never `Debug`,
  never written to the interface. The interface is rewritten atomically and
  validated as regular, owned, mode 0600.
- `provision`: `--apply` refuses without `--acknowledge-credential-copy`; the
  destination operator token is created with `create_new` + `O_NOFOLLOW` +
  mode 0600, without overwrite, and validated as regular/owned/0600.
- Errors expose only a bounded status/code; logs redact `authorization`,
  cookie/password/secret/token assignments and standalone `Bearer` values.
- No prompt, raw provider response or plaintext provider credential is written
  by these tools.

## Bounds and failure handling

- Every wait has an explicit deadline when the caller supplies one; readiness
  defaults to 300 s for `start`. `wait_url` and every `podman exec` used for
  readiness have connect/read/write or operation timeouts.
- A failed `snapshot` stop writes no index. A failed `restore` `down -v` aborts
  before creating/importing any volume. A failed per-volume chown removes only
  the volume created by that restore and aborts.
- Durable start-failure capture writes compose ps, inspect fields and redacted
  runtime/supervisor logs to the artifacts and run directory.

## Tests and evidence

- `cargo test -p xtask --bin factory-e2e --locked` — 58 passed.
- `cargo clippy -p xtask --all-targets --locked -- -D warnings` — PASS.
- Python harness — 308 passed, 11 skipped.
- Rust↔Python parity — 5 passed, including live Python verdicts/evidence and
  default `scenariosRan`.
- Podman adapter — 17 passed; runtime-broker libpod-info — 1 passed.
- Real author-run evidence is in
  `identity-facts-evidence-20261119/round-20261125-deepseek/` and
  `/home/james/.local/share/software-factory/identity-facts-evidence-20261119/round-20261125-deepseek/`.

## Cutover and rollback

1. Placement reviewer approves this inventory (including the credential copy
   boundary) **before** any further host-mutating/credential run.
2. Re-run `start` and `start --restore` on a fresh owned project and capture a
   healthy runtime/supervisor/Core.
3. Re-run `bind --apply` with a clean SHA-bound log and `provision --check`
   against a disposable source.
4. Run the remaining canonical stages against the Rust-started stack and
   compare with Python.
5. Only then change `.github/workflows/compose-e2e.yml`, retire Python and
   delete the shim. **This slice does none of that.**

Rollback is simply to keep using `python3 scripts/e2e/scenario.py`; no product
path, Compose file, CI workflow or Python oracle is changed by this slice.

## Explicit non-goals

- No privileged coordinator service, host Podman socket or second engine.
- No host Rust/Cargo/Node requirement for the product.
- No installed-product dependency on `xtask` or `factory-e2e`.
- No weakening of Python oracles, quality policy or protected negatives.
- No cutover approval; independent re-review of the final SHA is still required.

## Placement template

### Trust class

**LEVEL B — host process using the existing developer/CI Podman/Compose
authority.** It is not a sandbox, not a product runtime and not an isolation or
credential-confinement boundary. The helper containers used for snapshot
restore and provisioning are rootless child containers; their root is the
container user namespace root, not host root.

### Alternatives considered

| Alternative | Why not selected |
|---|---|
| Run lifecycle/readiness inside `factory-e2e-core` | Would require a host Podman socket, privileged coordinator or second engine; forbidden by ADR-0024/0025 |
| Keep every operation in Python | Leaves the authorized cutover debt and the requested Rust parity slice incomplete |
| A separate host daemon | Adds a process, credential boundary and lifecycle without a demonstrated need |
| Host bootstrap + in-Compose coordinator (selected) | Reuses the existing host Podman boundary for CLI work and keeps HTTP/readiness inside Compose |

### Lifecycle

1. `init-run` creates a 0700 run directory and 0600 marker.
2. `prepare` creates the disposable Git/model layout.
3. `prebuild` builds candidate-bound images; `start` performs ownership-checked
   `down -v` (abort on failure), `up`, one-shot and readiness checks.
4. `snapshot` stops the stack (abort if stop fails), exports volumes and writes
   a validated index with credential classification.
5. `restore` refuses credential snapshots without acknowledgement, validates
   the exact volume set and each tar, aborts on `down -v` failure, extracts with
   `tar --same-owner --preserve-permissions` in a narrow helper container,
   aligns the volume root with the first archive owner and verifies the archive
   (accepting mode-only differences). Mixed ownership is preserved; any failure
   removes only the volumes created by that restore.
6. `cleanup` removes the project stack/volumes and, unless
   `--keep-snapshots`/`--keep` is set, removes the owned snapshots; it reports
   the snapshot state explicitly.
7. A hold or failure leaves the run directory and diagnostics for review; no
   blind deletion and no foreign volume/run directory is touched.

### Resources and bounds

- One dedicated project, one loopback port, one owned run directory.
- Index <=16 MiB; archive <=64 GiB; snapshot directory 0700, files 0600.
- `start` readiness defaults to 300 s; operation and readiness exec calls have
  timeouts; `prebuild` can use the caller's total run deadline.
- Tool image must be the pinned dev image or a sha256 digest; helper containers
  use `--pull=never`, `--network none`, read-only rootfs, cap-drop ALL and
  `no-new-privileges` (plus DAC_OVERRIDE only where reading an owned volume
  requires it).

### Risks and mitigations

| Risk | Mitigation |
|---|---|
| Credential copy from a product source | `provision --apply` is CLI-blocked in this slice; no default product source; source must be disposable and quiescent by mounted volume; explicit credential-copy acknowledgement remains only a future precondition |
| Rootless volume import flattens ownership | Extract with `tar --same-owner --preserve-permissions`, validate the tar, align the volume root with the first archive owner, accept only mode-only compare differences, roll back created volumes |
| Host environment leaks tokens/providers | Strip `FACTORY_OPERATOR_TOKEN`, `*_TOKEN`, `*_KEY`, `*_SECRET`, provider/AWS/OpenAI variables before Compose/Podman |
| Token in argv/Debug/logs | Env or owned 0600 file only; no token-bearing `Debug`; bounded error codes; Bearer/secret redaction |
| Failed stop/down or partial restore | Explicit failure checks before index creation/import; exact-name rollback |
| Arbitrary run dir/project/volume | Root + strict `FACTORY_E2E_ROOT` child + project/port marker + exact volume set; symlink refusal |

### Final placement conditions (fixture subset)

| Condition | Status |
|---|---|
| R1 restore absent `containsCredentials` = sensitive; snapshot credential ack; cleanup keeps snapshots on failed down | **GREEN** |
| R2 diagnostics stdout/stderr/logs redacted and mode 0600 | **GREEN** |
| R3 reject product-like `software-factory-*`/`_` and `*-uat*` projects; bind repository fixture/confirmation | **GREEN** |
| R4 recovery volume inventory untouched | **GREEN at inventory time** (9 projects/43 volumes, 640 `master.key`, Owner decision); the named volumes/containers were absent at the final check and this lane issued no deletion command |
| R5 provision rollback removes operator token and checks master.key/token | **GREEN (latent; apply blocked)** |
| R6 bind project-id rejected; fixture repository or explicit disposable confirmation | **GREEN** |
| R7 provision volumes labelled/verified by exact name before rollback | **GREEN (latent; apply blocked)** |
| R8 placement header/table/map aligned to APPROVED_WITH_CONDITIONS | **GREEN** |
| R9 final evidence README and fmt/clippy in the gate log | **GREEN** |

### Independent review

Placement decision: **APPROVED_WITH_CONDITIONS** from the coordinating reviewer.
Conditions R1–R9 are implemented; host evidence was regenerated (`start`,
`start --restore`, `bind --apply`, `snapshot`, `cleanup`, synthetic
`provision --check`). External review identifier `e652b15e` is referenced by
the coordinator; it is not present in this worktree, so it is provenance, not
local evidence. A fresh independent re-review of the final SHA and evidence is
required before cutover.

### Decision

**APPROVED_WITH_CONDITIONS for placement; cutover NOT APPROVED.** Implementation
may continue with host `start`/`start --restore`/`bind --apply`/`snapshot`/
`cleanup`/synthetic `provision --check` after the conditions and gates are green.
`provision --apply` and `recovery execute` remain **BLOCKED**. CI, Python
retirement and Python oracle changes remain out of scope.
