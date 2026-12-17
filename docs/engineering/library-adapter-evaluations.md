# Library adapter evaluations — lifecycle and filesystem slice

**Status:** recorded per [dependency selection](dependency-selection.md). `IMPLEMENTED`
means the first-party call sites use the library; it is not product acceptance.
Windows behavior remains `NOT_TESTED` until a Windows job exists.

Candidate base: `12f420936224c3553745020e9d6385007b499d98`.

## tokio-util 0.7.20

- **Need:** cancel Factory-owned provider background tasks and join them with a
  bound, without treating task cancellation as proof that the external provider
  process/container stopped.
- **Existing:** `tokio::spawn` + `JoinHandle::abort` + `Arc<AtomicBool>` in
  `provider_sandbox`.
- **Evidence:** MIT; MSRV 1.85; already resolved transitively through
  `tower-http`/`reqwest`; feature `rt` adds only names already in the graph
  (`futures-util`, `tokio` already direct). No OSV advisory found on
  2026-11-24 (`api.osv.dev` query for `crates.io`).
- **Decision:** `ADOPTED` in `provider_sandbox` for `CancellationToken` +
  `TaskTracker`. Cancellation closes the tracker; explicit child kill/wait and
  runtime-broker container absence checks remain the cleanup authority.
- **Alternatives:** `JoinSet` requires mutable access and retains results; a
  hand-rolled counter repeats an available primitive.

## process-wrap 10.0.2

- **Need:** own the process group of deterministic check commands so a timeout
  signals descendants, not only the direct child.
- **Existing:** manual `CommandExt::process_group` + `/proc` scanning in the
  browser server lifecycle (retained unchanged); direct-child kill in the
  verifier test-support runner.
- **Evidence:** Apache-2.0 OR MIT; MSRV 1.87; no OSV advisory found on
  2026-11-24. Chosen over 11.0.0 because 10.0.2 uses `nix ^0.31`, already
  resolved as 0.31.3, while 11.0.0 requires `nix ^0.32` and a new major for no
  required capability. Minimal features: `process-group`, `kill-on-drop`,
  `tokio1` (no job-object/creation-flags/tracing).
- **Decision:** `ADOPTED` in the verifier's test-support check runner and
  verifier unit tests only. Production verification still executes checks in a
  runtime-broker container. A descendant that creates a new session can escape
  the group; a reparented grandchild may also remain a zombie until PID 1 reaps
  it, so the test asserts it is not running rather than that its PID vanished.
  This is lifecycle bounding, not isolation.
- **Windows:** plain direct-child fallback, `NOT_TESTED`.

## cap-std 4.0.3

- **Need:** read lockfile, Cargo config, evidence and the vendor tree through an
  anchored directory handle instead of `root.join(relative)` plus a separate
  `std::fs` call, closing the validate-then-open pathname race.
- **Evidence:** Apache-2.0 WITH LLVM-exception OR Apache-2.0 OR MIT. The only
  OSV advisory (`GHSA-hxf5-99xg-86hw`, Windows device-name sandbox escape) is
  fixed in 3.4.1, so 4.0.3 is not affected. No declared `rust-version`; build
  compatibility must be verified with the pinned Rust 1.90.0 job. Adds
  `cap-primitives`, `io-extras`, `fs-set-times`, `maybe-owned`, and reuses the
  existing `rustix`/`ipnet` graph.
- **Decision:** `ADOPTED` in `dependencies.rs` for anchored reads and the vendor
  hash walk. Vendor digest inputs (relative names, byte order, file bytes) are
  unchanged. `rustix` must resolve to **1.1.6 or newer**; 1.1.5 is affected by
  `RUSTSEC-2026-0486`.
- **Boundary:** a capability directory handle reduces pathname races. It is not
  process, credential or OS isolation, and the Factory does not claim otherwise.

## constant_time_eq 0.6.1

- **Need:** one constant-time byte comparison for bearer tokens and digest
  strings instead of seven private copies.
- **Evidence:** CC0-1.0 OR MIT-0 OR Apache-2.0; MSRV 1.66; already resolved
  transitively through `zip`; no OSV advisory found on 2026-11-24; pure Rust,
  SIMD paths on x86_64/aarch64.
- **Decision:** `ADOPTED` through `native/src/secure_compare.rs`. Equal-length
  inputs compare without data-dependent branches; unequal lengths return
  `false` (only the already-public length differs). Call sites pass fixed-length
  digests/capabilities or length-bounded tokens.
- **HMAC tags:** `attempt_grant` keeps the existing hex wire format and digest
  but verifies with `ring::hmac::verify` instead of re-encoding a tag and
  comparing strings. No new algorithm or digest change.
- **Core binary:** `native/src/bin/core.rs` now imports the shared helper; the
  private copy is removed. This is a pure call-site migration with no
  authorization-policy change.

## Rejected alternatives

- Direct `subtle`: correct primitive, but `constant_time_eq` is purpose-built,
  already in the graph, and exposes the exact slice operation needed.
- Direct `rustix` for path anchoring: lower level than required and would
  reimplement the capability handle that `cap-std` provides.
- Replacing the browser server's explicit `/proc` process-group ownership with
  `process-wrap`: the browser lifecycle verifies PID/start-time/group absence and
  has dedicated fault-injection tests; a crate swap would weaken evidence.

## Verification recorded for this candidate

Commands ran in the canonical `software-factory-dev:local` container with the
pinned Rust 1.90.0 toolchain, `--locked`, and an exact `git archive` export of
the candidate commit. The rebased candidate includes the Git lane at
`ac5a26a7`.

- `cargo fmt --all -- --check`: pass.
- `cargo check --locked -p factory-native --lib --bins`: pass.
- `cargo clippy --locked -p factory-native --lib --bins -- -D warnings`: pass.
- `cargo clippy --locked -p factory-native --features test-support --bin factory-verifier --tests -- -D warnings`: pass.
- `cargo test --locked -p factory-native --lib`: **1204 passed**, 0 failed,
  4 ignored.
- `cargo test --locked -p factory-native --bin factory-verifier`: 12 passed,
  including the process-group timeout test.
- Targeted `attempt_grant`, `dependencies`, `provider_sandbox`, runtime-broker
  and supervisor tests: pass.
- `cargo tree ... -i rustix`: a single `rustix 1.1.6`.
- `cargo audit --file Cargo.lock`: exit 0; one pre-existing `chrono`
  unmaintained warning; no rustix/heapless warning in this slice.
- `cargo-deny 0.18.4` (checksum-verified musl release): `bans`, `licenses` and
  `sources` pass; advisory status is covered by `cargo audit`.

These are implementer self-tests. Independent review and the Quality Gate remain
authoritative. The SHA-bound log and checksum evidence live under
`docs/evidence/lifecycle-fs-library-adapters-2026-11-24/`.
