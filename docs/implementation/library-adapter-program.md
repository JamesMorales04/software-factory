# Library adapter migration program

**Status:** implementation in progress. This record is the program matrix and
the first-slice Action. It is not an acceptance claim and does not authorize a
runtime cutover.

**Candidate context:** branch `sf-library-adapters-20261124`, Rust 1.90.0,
rootless Compose development image, current `factory-native` runtime.

## Authority and boundaries

- Core keeps repository identity, candidate binding, authorization, leases,
  budgets, Quality Gate acceptance and delivery rights. A library may perform an
  operation; it never decides whether Factory is authorized to perform it.
- This program does not change Workspace authorization, gates, provider
  credentials, delivery policy, runtime topology or Office behavior.
- `native/src/bin/core.rs`, its database modules, `native/src/observability.rs`
  and the environment builder are out of scope.
- Productive cutover requires parity evidence and independent review of the
  exact candidate. Until then the new adapters are not called by runtime code.
- No permanent dual implementation is created. The existing CLI/custom path is
  retired module by module after the adapter passes parity, review and a
  controlled cutover.
- The Compose private engine and narrow runtime broker remain the execution
  boundary. No host socket, rootful fallback, Docker fallback, TCP endpoint or
  topology change is introduced by an adapter.

## Designed paths

| Capability | Adapter home | First integration point (later slice) | Status |
|---|---|---|---|
| Git read model | `native/src/git_adapter.rs` (temporary `git-adapter` feature, default off) | `native/src/repository.rs`, `native/src/candidate_diff.rs`, `native/src/project_files.rs` | `FIRST_SLICE_WRITTEN` (focused checks pending) |
| Podman engine client | `native/src/podman_adapter.rs` (next slice) | Narrow runtime broker only; discovery must fail closed when the private engine exposes no approved endpoint | `SPIKE_NEXT` |
| GitHub REST | `native/src/github.rs` refactor behind `octocrab` | Core issue/delivery sync; Core retains token scope, policy and delivery decisions | `EVALUATED` |
| MCP transport/gateway | `native/src/tool_gateway.rs`, `native/src/context7.rs` | Core tool gateway only; `rmcp` is a P1 candidate, never a direct agent-to-server path | `BACKLOG_P1` |
| CIDR arithmetic | `native/src/dependency_egress.rs` via `ipnet` | Dependency egress proxy peer subnet and allowlist checks | `ADAPTER_WRITTEN` (focused checks pending) |
| HTTP parsing | `native/src/` bounded protocol module via `httparse`/Hyper | Provider and broker HTTP edges only where a maintained parser replaces a hand-written parser | `EVALUATED` |
| Filesystem capability | `native/src/` capability module via `cap-std`/`rustix` | Workspace/archive path handling where an anchored directory reduces races; no isolation claim | `EVALUATED` |

## Dependency evidence (checked 2026-11-24)

| Crate | Version | License | MSRV / Rust 1.90 | Decision |
|---|---|---|---|---|
| `gix` | 0.90.0 | MIT OR Apache-2.0 | 1.88, compatible | Adopt for the first read-only Git slice. 0.91.0 declares Rust 1.95 and is **BLOCKED** by the pinned 1.90.0 toolchain; it must not be forced. |
| `git2` | 0.21.0 | MIT OR Apache-2.0 | not declared | Rejected for this slice: native libgit2 dependency and no additional capability over `gix` for immutable object reads. |
| `bollard` | 0.21.1 | Apache-2.0 | not declared | Candidate for the Podman slice after endpoint/authorization spike. |
| `podman-api` | 0.11.0 | MIT | not declared | Alternative candidate; lower activity and no advantage established. |
| `octocrab` | 0.54.9 | MIT OR Apache-2.0 | 1.85.0, compatible | Candidate for the GitHub slice; must preserve redirect, token and response-bound rules. |
| `ipnet` | 2.12.2 | MIT OR Apache-2.0 | stable | Candidate for the CIDR slice. |
| `httparse` | 1.10.1 | MIT OR Apache-2.0 | stable | Candidate for the HTTP parsing slice. |
| `cap-std` | 4.0.3 | Apache-2.0 WITH LLVM-exception OR Apache-2.0 OR MIT | not declared | Candidate for the filesystem slice. |
| `rustix` | 1.1.5 | Apache-2.0 WITH LLVM-exception OR Apache-2.0 OR MIT | 1.65, compatible | Candidate for syscall-level checks that `cap-std` does not cover. |
| `rmcp` | 3.11.0 | Apache-2.0 | 1.88, compatible | **P1 backlog, not adopted.** Candidate replacement for the hand-written MCP transport in `tool_gateway.rs`/`context7.rs`; parity must cover transport, role policy, catalog, timeouts, rate limits and Core-owned audit before adoption. |
| `subtle` | 2.6.1 | BSD-3-Clause | stable | Adjacent backlog candidate for duplicated constant-time comparisons; no change in the first slice. |

License/MSRV entries are primary metadata from crates.io/docs.rs. Advisory and
license-policy evidence is produced by `cargo audit`/`cargo deny` in the
Compose development image for the exact candidate; absence of a recorded run is
`NOT_TESTED`, not a pass. The development image does not contain `cargo-deny`;
the authorized ephemeral workflow downloads the official 0.18.4 musl release
(`sha256 f476ee4e3213f13ef40a47b0f3ccc4d14a0011d7dd5abfeb9846d5c1d62a9a42`)
into the container, verifies the published checksum and runs
`cargo-deny --locked --features git-adapter check licenses bans sources`. It is
not a host install and does not change the Factory image.

A throwaway resolution of the exact `gix` 0.90.0 feature set selected 126
packages with **no declared `rust-version` above 1.90**. The workspace resolver
is v2, so the focused lock window had to pin the transitive packages that
newly require Rust 1.95:

- `gix-parallel` 0.50.1 (not 0.50.2)
- `gix-packetline` 0.24.1 (not 0.24.2)
- `faster-hex` 0.10.1 only (the 2.x line was removed)
- `parking_lot` 0.12.5 / `parking_lot_core` 0.9.12 / `lock_api` 0.4.14
- `syn` 3.0.10 is required by `gix-macros` 0.2.2

`ipnet` 2.12.2 has no non-optional dependencies. The lock diff contains the gix
closure plus the required `syn` bump; unrelated locked versions are preserved.
Advisory, license and build evidence still requires the focused Compose run.

### Advisory closure: `heapless` 0.8.0

The first audit found nine `heapless` 0.8.0 unsound advisories
(RUSTSEC-2026-0574 through RUSTSEC-2026-0582) pulled by `faster-hex` 0.10.1's
no-alloc target dependency. The alloc path does not use heapless, but the crate
is still compiled and audited. The selected fix is a minimal verifiable vendor
patch of `faster-hex` 0.10.1 that backports the 2.0.0 feature split:

- `heapless` 0.9.4 is optional under `heapless-09`;
- no-alloc string helpers are gated on `all(not(feature = "alloc"), feature = "heapless-09")`;
- the default `std`/`alloc` build does not compile heapless;
- alloc-path encoding/decoding behavior is unchanged.

`vendor/faster-hex/PATCH.md` records the published crate checksum, exact diff,
MIT license, verification commands and removal condition. The workspace
`[patch.crates-io]` selects the vendor copy. The patch must be removed when a
published `faster-hex` with the same feature split supports Rust 1.90.

`canonicalize` followed by `open` is not a TOCTOU-free capability boundary. A
path can be replaced between those calls; the adapter is `TRUSTED_LOCAL` and
grants no isolation.

## First slice Action

**Scope:** add a read-only typed Git adapter backed by `gix` 0.90 with no
runtime caller, plus parity and negative tests against a hardened Git CLI.

**Paths:**

- `native/src/git_adapter.rs`
- `native/src/lib.rs` (module registration only)
- `native/Cargo.toml`, `Cargo.lock` (`gix` dependency)
- `native/tests/git_adapter_parity.rs`
- this record

**Acceptance criteria:**

1. `head()` returns the exact commit id, tree id and ordered parent ids.
2. `commit(id)` returns the same typed projection for an exact object id.
3. Reads are isolated from global/system Git configuration and environment
   overrides; repository-local configuration is strict and replacement objects
   are disabled explicitly. The oracle uses a clean command-local environment
   and `-c core.useReplaceRefs=false`, because Git 2.39 does not let
   `GIT_NO_REPLACE_OBJECTS` override a repository-local true value.
4. Untrusted repositories, unborn HEADs, malformed ids, hash-length
   mismatches, missing objects, non-commit objects, over-limit parents,
   overlarge commit objects and overlong HEAD reference names fail with typed
   errors.
5. Results match the hardened oracle for linear history, merge parent order,
   detached HEAD, replacement refs, tree identity, bare repositories and linked
   worktrees.
6. The external-owner trust rejection is implemented through
   `bail_if_untrusted` but is `NOT_TESTED` because the development container
   cannot create a repository owned by a different UID.
7. The adapter is behind the temporary `git-adapter` feature (default off);
   only focused test/clippy commands enable it, so default product builds do not
   compile the `gix` closure. Remove the feature at cutover.
8. No production module calls the adapter yet; no authority, gate, schema,
   runtime or Office behavior changes.

## Candidate ledger

| SHA | Scope | State |
|---|---|---|
| `7f7f87b7755a3317a01770b72d1550c7022dd9b8` | Git matrix + read-only adapter + parity tests | Review submitted; compile/lock/parity checks pending. Superseded by the fix below for check purposes. |
| `82fa6013e3bc86db9241aee6ed460463540dab23` | CIDR `ipnet` integration + boundary tests | Review submitted; focused checks pending. |
| `a058ae03738e27326e73f8dc1952ef48944f1814` | Git adapter compile/lifetime corrections | Superseded by the CIDR parity-test commit below for the focused window. |
| `9c0aead347c3e43a302af58c8c5b219a2917043a` | CIDR reference-mask parity test | Current Git/CIDR candidate for the focused Compose window; no check result yet. |

`Cargo.lock` is intentionally untouched until that window. The first focused
run must add only the `gix`/`ipnet` closure, then the diff is compared before a
locked re-run. No candidate in this ledger is accepted or independently
verified.

## Remaining slices

| Slice | Required evidence before cutover |
|---|---|
| Podman discovery/client | Compose private-engine compatibility, fail-closed endpoint validation, no host/rootful/Docker/TCP fallback, negative discovery tests, cancellation and orphan behavior. |
| Git worktree/lineage expansion | Exact worktree cleanup, symlink/gitlink rejection, candidate lineage and hardened-config parity before replacing any CLI call. |
| GitHub | Do not reject the `octocrab` token client before testing an isolated instance with explicit redirect refusal, configurable response bounds, token non-disclosure and rate-limit classification; then prove issue/delivery parity. |
| CIDR | Exact prefix/host-bit validation and peer-subnet containment parity. |
| HTTP | Request boundaries, header limits, malformed input and no second HTTP stack at a boundary that already owns one. |
| Filesystem | Anchored-directory behavior, symlink/race negatives and explicit statement that capability APIs are not isolation. |
| MCP (`rmcp`) | P1. Transport/client parity, role-scoped catalog, timeouts, rate limits, response bounds and Core-owned audit. `rmcp` is never connected directly to a Worker, Reviewer, Verifier or model. |
| SQLx offline queries | Evaluate compile-time checked/offline metadata without replacing the vendored SQLite workaround or changing migrations. Compare query ownership and build-time cost before adoption. |
| Constant-time comparisons | Inventory duplicated `constant_time_eq` implementations; evaluate one reviewed primitive (for example `subtle`) without changing any authorization decision in this program. |

Each slice is independently reviewed by an implementer-independent reviewer on
the exact SHA before merge. The author cannot self-accept.
