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
| Git read model | `native/src/git_adapter.rs` | `native/src/repository.rs` migrated; `candidate_diff.rs`/`project_files.rs`/`db/projects.rs` still CLI | `CUTOVER_WRITTEN` (shallow fix checks pending) |
| Podman engine client | `native/src/podman_adapter.rs` | Private in-container API socket; typed preflight reads native `libpod/info`, and volume/container/image existence is wired; all removals, container/network/copy operations remain CLI | `PARTIAL_CUTOVER` (Compose lifecycle/review pending) |
| GitHub REST | `native/src/github.rs` single reqwest 0.13 alias `reqwest_rmcp` for every operation | Core issue/delivery sync; Core retains token scope, policy and delivery decisions. No octocrab transport and no GitHub use of reqwest 0.12 | `TRANSPORT_CONSOLIDATED` |
| MCP transport/gateway | external owner `7c0b7428` (`tool_gateway.rs`, `context7.rs`) | Core tool gateway only; `rmcp` is a P1 candidate, never a direct agent-to-server path | `EXTERNAL_OWNER` |
| CIDR arithmetic | `native/src/dependency_egress.rs` via `ipnet` | Dependency egress proxy peer subnet and allowlist checks | `FOCUSED_CHECKS_PASS` |
| HTTP parsing | `native/src/dependency_egress.rs` CONNECT parser via `httparse` | Dependency egress proxy only; provider/broker HTTP stacks unchanged | `ADOPTED` (delta review pending) |
| Filesystem capability | external owner `bb675451` (`cap-std`/`rustix`) | Anchored filesystem/lifecycle paths; no isolation claim | `EXTERNAL_OWNER` |

## Dependency evidence (checked 2026-11-24)

| Crate | Version | License | MSRV / Rust 1.90 | Decision |
|---|---|---|---|---|
| `gix` | 0.90.0 | MIT OR Apache-2.0 | 1.88, compatible | Adopt for the first read-only Git slice. 0.91.0 declares Rust 1.95 and is **BLOCKED** by the pinned 1.90.0 toolchain; it must not be forced. |
| `git2` | 0.21.0 | MIT OR Apache-2.0 | not declared | Rejected for this slice: native libgit2 dependency and no additional capability over `gix` for immutable object reads. |
| `bollard` | 0.21.1 | Apache-2.0 | not declared | **Adopted** for the private engine API (`version`/`info` and read-only existence). Forced removal stays on the local CLI with exact `volume rm --force` parity. |
| `podman-api` | 0.11.0 | MIT | not declared | Alternative candidate; lower activity and no advantage established. |
| `octocrab` | 0.54.9 | MIT OR Apache-2.0 | 1.85.0, compatible | **RETIRED (2026-11-25).** Its extra-headers layer always emits `User-Agent: octocrab` before caller headers and offers no override; `build_with_reqwest` appends rather than replaces, so the required exact `Accept`, `X-GitHub-Api-Version` and `User-Agent` contract cannot be met. All GitHub operations use the single reqwest 0.13 alias `reqwest_rmcp` with `rustls-no-provider` + ring, redirects/proxies disabled, 20 s timeout, 16 MiB body bound and status-before-body classification. Removing octocrab also removes its `cargo-platform 0.3.2` lock pin and the unused `http-body`/`http-body-util` direct dependencies; no dependency version was raised. |
| `ipnet` | 2.12.2 | MIT OR Apache-2.0 | stable | Candidate for the CIDR slice. |
| `httparse` | 1.10.1 | MIT OR Apache-2.0 | stable | **Adopted** for the dependency-egress CONNECT parser; focused tests/audit/deny PASS, final delta review pending. |
| `cap-std` | 4.0.3 | Apache-2.0 WITH LLVM-exception OR Apache-2.0 OR MIT | not declared | External owner `bb675451`; not this lane. |
| `rustix` | 1.1.5 | Apache-2.0 WITH LLVM-exception OR Apache-2.0 OR MIT | 1.65, compatible | External owner `bb675451`; their candidate moves to 1.1.6 and clears RUSTSEC-2026-0486. |
| `rmcp` | 3.11.0 | Apache-2.0 | 1.88, compatible | External owner `7c0b7428`; removed from this lane's backlog. |
| `subtle` / `constant_time_eq` | 2.6.1 / 0.6.1 | BSD-3-Clause / MIT | stable | External owner `bb675451`; shared `secure_compare` helper, not this lane. |

License/MSRV entries are primary metadata from crates.io/docs.rs. Advisory and
license-policy evidence is produced by `cargo audit`/`cargo deny` in the
Compose development image for the exact candidate; absence of a recorded run is
`NOT_TESTED`, not a pass. The development image does not contain `cargo-deny`;
the authorized ephemeral workflow downloads the official 0.18.4 musl release
(`sha256 f476ee4e3213f13ef40a47b0f3ccc4d14a0011d7dd5abfeb9846d5c1d62a9a42`)
into the container, verifies the published checksum and runs
`cargo-deny --locked check licenses bans sources`. It is not a host install and
does not change the Factory image.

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
7. `native/src/repository.rs` now reads identity, roots and base tips through
   the adapter; the temporary `git-adapter` feature is removed and `gix` is a
   normal dependency. Candidate diff and project-file CLI reads remain until
   their own parity/review slices.
8. No authority, gate, schema, runtime or Office behavior changes.

## Candidate ledger

| SHA | Scope | State |
|---|---|---|
| `7f7f87b7755a3317a01770b72d1550c7022dd9b8` | Git matrix + read-only adapter + parity tests | Review submitted; compile/lock/parity checks pending. Superseded by the fix below for check purposes. |
| `82fa6013e3bc86db9241aee6ed460463540dab23` | CIDR `ipnet` integration + boundary tests | Review submitted; focused checks pending. |
| `a058ae03738e27326e73f8dc1952ef48944f1814` | Git adapter compile/lifetime corrections | Superseded by the CIDR parity-test commit below for the focused window. |
| `9c0aead347c3e43a302af58c8c5b219a2917043a` | CIDR reference-mask parity test | Current Git/CIDR candidate for the focused Compose window; no check result yet. |
| `fcb5d82ec1758bc2bfe1ceb3c153c67d99553094` | GitHub token/repository read via octocrab transport | **SUPERSEDED history.** octocrab is retired because its hardcoded `User-Agent: octocrab` and appended caller headers cannot satisfy the required exact-header contract. Not a candidate and never accepted. |
| `be2e3225591864b6626a9ce0298e02315f66ffcc` | GitHub transport on integration `70d233b3`: single `reqwest_rmcp` (reqwest 0.13), exact required headers, octocrab retired, recovery/idempotency coverage | Local candidate. `fmt --check`, `check --locked`, `clippy -D warnings`, 36 GitHub tests, 2 `spec_publish` tests and 1361 lib tests PASS with isolated `/target/github`; evidence `github-v2-final-gates-be2e3225591864b6626a9ce0298e02315f66ffcc-20261125T184238Z.log` under `/home/james/.local/share/software-factory/identity-facts-evidence-20261119/round-20261125-deepseek/`. This evidence row is part of the final candidate tree; only this row differs from the tested commit. Independent review and acceptance pending. |

The GitHub delta on top of `70d233b3` adds only the `serde_urlencoded` edge to
reqwest 0.13 for the `query` feature. The Podman `bollard` closure is already
present in the integration lock; no package version changed, and `octocrab` and
`cargo-platform 0.3.2` are absent.

`Cargo.lock` is intentionally untouched until that window. The first focused
run must add only the `gix`/`ipnet` closure, then the diff is compared before a
locked re-run. No candidate in this ledger is accepted or independently
verified.

## Remaining slices

| Slice | Required evidence before cutover |
|---|---|
| Podman discovery/client | Private API preflight and read-only existence are wired under `docs/implementation/podman-adapter-action.md`; forced removal stays CLI because the Podman 5.8.9 compatible handler returns 409 instead of cascading through containers. Remaining: Compose private-engine lifecycle/reconciliation, container/network/copy migration, no-host-socket acceptance and independent review. |
| Git candidate diff/project files | Exact tree/blob parity, symlink/gitlink rejection and hardened-config parity before replacing the remaining CLI reads. `native/src/db/projects.rs` still shells out for `rev-parse --show-toplevel`, `symbolic-ref` and `remote get-url`. |
| Git shallow/trust edges | Shallow-boundary commits are treated as roots to match `git rev-list --max-parents=0 HEAD`. `inspect` expects the repository root/worktree, not a subdirectory. Base refs support refs and full object ids, not abbreviated ids or revision expressions. Foreign-owner rejection remains `NOT_TESTED`. |
| GitHub | All GitHub operations use the single reqwest 0.13 alias `reqwest_rmcp` with exactly one `Accept` (JSON, or diff media type for the diff read), `X-GitHub-Api-Version: 2022-11-28` and `User-Agent: software-factory-core` per request. Issue/pagination/delivery operations retain the existing policy/error/bounds/idempotency logic; no GitHub path uses reqwest 0.12 or octocrab. Preserve redirect refusal, token non-disclosure, response bounds, status-first classification and rate-limit behavior. |
| CIDR | Exact prefix/host-bit validation and peer-subnet containment parity. |
| MCP (`rmcp`) | External owner `7c0b7428`: transport/client parity, role-scoped catalog, timeouts, rate limits, response bounds and Core-owned audit. |
| Filesystem/lifecycle | External owner `bb675451`: anchored capability, cancellation versus process cleanup, process-group timeout, shared constant-time compare. |
| SQLx offline queries | Evaluate compile-time checked/offline metadata without replacing the vendored SQLite workaround or changing migrations. Compare query ownership and build-time cost before adoption. |
| Constant-time comparisons | Inventory duplicated `constant_time_eq` implementations; evaluate one reviewed primitive (for example `subtle`) without changing any authorization decision in this program. |

Each slice is independently reviewed by an implementer-independent reviewer on
the exact SHA before merge. The author cannot self-accept.
