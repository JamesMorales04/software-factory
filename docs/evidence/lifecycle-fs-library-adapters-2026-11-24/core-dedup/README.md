# Core `constant_time_eq` call-site migration

**Status:** implementer self-test evidence; not independent verification or
acceptance.

## Candidate binding

| Field | Value |
|---|---|
| Code candidate | `4d74d2dc8462968641d5b6ce63b8374d163783ef` |
| Candidate tree | `f948f693f943a0e2492eb7a2a4d9393f831952a4` |
| Derived from | `7efe4a48…` (this directory's parent evidence) |
| Base Git lane | `ac5a26a7` |
| Export | read-only `git archive 4d74d2dc…` |
| Export manifest SHA-256 | `6537d5d78e8766cbe5b73af9501962916e708ae6f10fb5c6dba9a30a920dcc69` |
| Image ID / digest | `43cebaa1…` / `sha256:284c5815…` |
| Rust | 1.90.0 |
| Captured | 2026-11-24T22:10:55Z |

`binding.txt` and `checks.log` are copied from that exact export.

## Change

`native/src/bin/core.rs` now imports
`factory_native::secure_compare::constant_time_eq`; its private copy is removed.
The three call sites (operator bearer, enrollment code, verifier/quality token)
are unchanged. There is no wire, digest, authorization or policy change. The
shared helper's exact negative and length-mismatch tests are unchanged.

## Focused checks (no full-suite rerun, per Root coordination)

| Command | Result |
|---|---|
| `cargo fmt --all -- --check` | exit 0 |
| `cargo check --locked -p factory-native --bin factory-core` | exit 0 |
| `cargo clippy --locked -p factory-native --bin factory-core -- -D warnings` | exit 0 |
| `cargo test --locked -p factory-native --lib secure_compare` | 2 passed, 0 failed |
| `cargo test --locked --features test-support -p factory-native --bin factory-core --no-run` | exit 0; core test binary compiled |

The earlier 1204-test full lib suite remains bound to `7efe4a48`; this change is
a pure two-line call-site migration plus import, so the integrated gate must
rerun the full suite before merge.

## Limits

- This removes the last known private `constant_time_eq` copy in the workspace.
- The core test binary was compiled but the full core test suite was not executed
  in this focused round.
- Independent review of the new SHA is still required; no PASS/ACCEPTED claim.
