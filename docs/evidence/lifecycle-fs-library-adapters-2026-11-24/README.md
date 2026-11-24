# Lifecycle / filesystem library-adapter candidate evidence

**Status:** implementer self-test evidence bound to an exact candidate. This is
not independent verification, acceptance or merge authorization. The independent
reviewer and Quality Gate remain authoritative.

**Follow-up:** the `core.rs` private comparison was later removed in
`4d74d2dc8462968641d5b6ce63b8374d163783ef`; see `core-dedup/` for the focused
evidence and `integration-target/` for the 13/13 `git_adapter_parity` target.
The 1204-test full-suite log below remains bound to `7efe4a48`.

## Candidate binding

| Field | Value |
|---|---|
| Code candidate | `7efe4a4830687591a5ab60b37ed23cbb7f7e7af5` |
| Candidate tree | `a65ee56307ee76e410c7520c2880bd93e44e8825` |
| Base Git lane | `ac5a26a7` (`style(git): apply rustfmt to shallow fixtures`) |
| Export | `git archive 7efe4a48…` into a read-only directory |
| Export manifest SHA-256 | `491f12442b9075f7528fcf2959158750d08f7ea37b6fa348e4551772ef85f909` |
| Worktree at capture | clean |
| Container image | `localhost/software-factory-dev:local` |
| Image ID | `43cebaa1770f687c7b25edf457db0e0a54207ff04112a28b1e8fb1325ce69bdc` |
| Image digest | `sha256:284c5815f74a61fc85d7f56f96cfcc6742b0748a118f04b2be1e151360def7af` |
| Rust | 1.90.0 (`1159e78c4 2025-09-14`) |
| Captured | 2026-11-24T20:17:31Z (binding), 20:17–20:24Z (checks) |

The logs in `logs/` were produced from that read-only export with
`CARGO_TARGET_DIR` outside the candidate. `binding.txt` records the export hash
and image identity.

This evidence directory is a documentation-only follow-up commit. At the
evidence commit, `git diff 7efe4a48..HEAD -- '*.rs' Cargo.toml Cargo.lock deny.toml`
is empty.

## Delivered slices

1. Shared `native/src/secure_compare.rs` over `constant_time_eq 0.6.1`; private
   copies removed from the database, dependency service, reviewer identity,
   runtime broker and supervisor. `attempt_grant` verifies HMAC tags with
   `ring::hmac::verify`; the digest and lowercase-hex wire format are unchanged.
2. `cap-std 4.0.3` anchored reads in `dependencies.rs` for lockfile, Cargo
   config, evidence and vendor traversal. Symlink escapes are rejected; the
   vendor hash input is pinned by test.
3. `tokio-util 0.7.20` `CancellationToken` + `TaskTracker` for provider sandbox
   bridge, monitor, stderr and connection tasks. Stop still performs explicit
   child kill/wait or container removal plus absence/socket confirmation.
4. `process-wrap 10.0.2` owned process group for the verifier test-support check
   runner. Timeout kills the group before the bounded wait; production
   verification still executes in the runtime broker.
5. `rustix` is a single `1.1.6` after the Git-lane rebase, clearing
   `RUSTSEC-2026-0486`.

## Checks

Raw output: `logs/checks.log`. Every command is labelled with start/end UTC and
exit code.

| Command | Result |
|---|---|
| `cargo fmt --all -- --check` | exit 0 |
| `cargo check --locked -p factory-native --lib --bins` | exit 0 |
| `cargo clippy --locked -p factory-native --lib --bins -- -D warnings` | exit 0 |
| `cargo clippy --locked -p factory-native --features test-support --bin factory-verifier --tests -- -D warnings` | exit 0 |
| `cargo test --locked -p factory-native --lib` | 1204 passed, 0 failed, 4 ignored |
| `cargo test --locked -p factory-native --bin factory-verifier` | 12 passed, 0 failed; includes `check_timeout_kills_the_owned_process_group` |
| `cargo tree --locked -p factory-native -i rustix` | single `rustix v1.1.6` |
| `cargo audit --file Cargo.lock` | exit 0; only pre-existing `chrono` unmaintained warning |

### cargo-deny 0.18.4

Raw output: `logs/cargo-deny.log`.

- Release asset:
  `https://github.com/EmbarkStudios/cargo-deny/releases/download/0.18.4/cargo-deny-0.18.4-x86_64-unknown-linux-musl.tar.gz`
- Published SHA-256: `f476ee4e3213f13ef40a47b0f3ccc4d14a0011d7dd5abfeb9846d5c1d62a9a42`
- Downloaded SHA-256: `f476ee4e3213f13ef40a47b0f3ccc4d14a0011d7dd5abfeb9846d5c1d62a9a42`
- Version: `cargo-deny 0.18.4`
- Metadata generated from the exact export:
  `cargo metadata --locked --format-version 1`
- Run: `cargo-deny check --metadata-path metadata.json --config deny.toml bans licenses sources`
- Result: `bans ok, licenses ok, sources ok`, exit 0.
- Duplicate-version notices are warnings from the existing graph (`base64`,
  `foldhash`, `getrandom`, `hashbrown`, `io-lifetimes`, `syn`), not denials.
- The `advisories` section of `deny.toml` remains disabled; `cargo audit` is the
  advisory check for this candidate.

## Superseded evidence

The earlier `/tmp/opencode/lifecycle-logs/tests2.log` recorded the intermediate
`11 passed; 1 failed` verifier run before the process-group test was corrected.
It is superseded by the SHA-bound `logs/checks.log` above, which shows
`12 passed` at the exact candidate and includes the corrected test. No
integration should use the earlier log.

## Risks and limits

- `native/src/bin/core.rs` still contains a private constant-time comparison; it
  was excluded because that file is under a concurrent Core integration edit.
  Move it to `secure_compare` at cutover.
- `process-wrap` is used only by the verifier test-support runner, not by
  production verification (runtime broker). A descendant that creates a new
  session can escape the group; a reparented grandchild may remain a zombie
  until PID 1 reaps it.
- Windows process-group behavior is `NOT_TESTED`; the non-Unix fallback kills
  only the direct child.
- `cap-std` reduces pathname races; it is not process, credential or OS
  isolation.
- No authorization, Owner protocol, policy waiver, budget, egress, lease or
  container-topology change is included.
