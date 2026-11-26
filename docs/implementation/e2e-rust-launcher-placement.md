# E2E Rust launcher placement assessment

**Status:** Level B host-process parity slice implemented; **placement review
required before further host mutation or credential execution**. This document
is the inventory, not an approval. Python remains the canonical runner and CI
is unchanged.

The author-run real validation described in
[e2e-rust-cutover-20261125.md](e2e-rust-cutover-20261125.md) happened before the
placement review requirement; no additional host-mutating or credential command
is executed until Reviewer70 (or the assigned placement reviewer) approves this
inventory.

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
| `restore` | `down -v`, volume create/import, chown | invoking non-root user; no token | exact Compose volume set; archive/symlink/project validation; single-owner archive; narrow chown container; no foreign volume | foreign/duplicate/traversal/symlink; down-failure; ownership |
| `manifest` | writes manifest | invoking non-root user; no token | owned run; candidate/tree/dirty binding; never PASS when dirty/changed | Python live parity, default `scenariosRan` |
| `diagnostics` | writes diagnostics | invoking non-root user; no token | owned run; bounded/redacted logs | redaction + failure capture |
| `cleanup` | `down -v`, removes known children | invoking non-root user; no token | marker required; only git/model/tmp/cookie; `--keep` returns KEPT | marker/pass/kept, symlink refusal |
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
- No claim of placement approval for the new host commands.
