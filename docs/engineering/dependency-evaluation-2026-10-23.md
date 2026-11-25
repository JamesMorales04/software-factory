# Dependency evaluation record — 2026-10-23

**Candidate context:** native Rust branch, Rust 1.90.0, SQLx SQLite, rootless Podman, hardened Git CLI. Versions checked with `cargo info` on 2026-10-23. This is an evaluation record, not an operational certificate.

**Addendum 2026-11-24:** the `toml`, `clap` and version-constraint rows below were checked against the crates.io API on 2026-11-24 (license, declared MSRV and RustSec advisory-directory presence).

| Area | Candidates | Decision | Rationale |
|---|---|---|---|
| JSON Schema | `schemars` 1.2.3, `jsonschema` 0.60.1 | **ADOPTED / IMPLEMENTED** | Rust-derived assessment schema, strict schema validation, provider keyword allowlist; 3 tests pass. |
| YAML parsing | `serde-saphyr` 2.0.0 | **EVALUATED / IMPLEMENTED** | Replaces `serde_yaml_ng` and its unmaintained `unsafe-libyaml` dependency (RUSTSEC-2024-0449) with maintained pure-Rust Serde deserialization and unknown-field rejection. Dual MIT/Apache-2.0, declared MSRV 1.89 (compatible with Rust 1.90). Focused registry and negative governance tests pass, and `cargo audit --file Cargo.lock` reports no advisories; Windows behavior is not separately exercised. |
| Git | `gix` 0.90 (MSRV 1.88), `git2` 0.21, hardened CLI | **RETAIN_CLI (evaluated)** | Current CLI is narrow, uses exact Git semantics and now disables hooks/replace/grafts/global config. A library migration needs a full worktree/lineage/cleanup equivalence suite; not justified in this increment. |
| Podman | `bollard` 0.21.1, `podman-api` 0.11, CLI | **RETAIN_CLI / SPIKE_REQUIRED** | Docker-compatible APIs may not expose every rootless Podman security control. The supervisor uses named-volume mounts but remains blocked on independent isolation and credential confinement; no API adoption without an explicit endpoint/authorization spike. |
| GitHub | `octocrab` 0.54.9 (MSRV 1.85) | **EVALUATED / NOT_ADOPTED** | Adapter candidate rejected: octocrab injects a hardcoded `User-Agent: octocrab` through its extra-headers layer, appends rather than replaces caller headers, and exposes no override, so the required exact `software-factory-core` header cannot be preserved. GitHub REST uses the single reqwest 0.13 transport in `native/src/github.rs`; Core delivery authority and token scope remain outside any library. |
| Filesystem | `cap-std` 4.0.3, `rustix` 1.1.5 | **EVALUATED / PARTIAL** | `create_new`, symlink-component checks and raw Git mode checks reduce fixture/write races. Full same-UID pathname-race elimination needs an anchored directory/container boundary; SEC-01 remains blocked. |
| Async lifecycle | `tokio-util` 0.7.20 | **EVALUATED / DEFER** | Current tasks are bounded and explicitly joined/aborted. Adopt `CancellationToken` when provider/supervisor lifecycle needs it. |
| SSE | existing bounded parser vs external crate | **RETAIN_CUSTOM** | Custom parser has byte-boundary, reconnect, malformed and size-limit tests. No replacement demonstrated better correctness. |
| Log redaction | `regex` 1.11.1 | **ADOPTED / IMPLEMENTED** | Already present transitively; direct use keeps the redaction rules declarative and testable. It masks registered role credentials plus bearer/keyed forms in Core/Supervisor log output. Redaction is best effort and does not authorize logging prompts, source bodies or secrets. |
| Dependency policy | `cargo-deny` 0.20.2 | **EVALUATE_BEFORE_ADOPTION** | Useful for license/source/duplicate policy; keep `cargo-audit` baseline and avoid overlapping unpinned tools. |
| TOML parsing | `toml` 1.2.2 (MSRV 1.85, MIT OR Apache-2.0), `toml_edit`, `serde-saphyr` | **ADOPTED (isolated helper)** | Replaces bespoke line scanning for `rust-toolchain.toml`, `mise.toml` and the strict Cargo source-replacement subset. The Cargo subset keeps its own fail-closed envelope (no arrays, inline tables, multiline strings, non-string values, quoted/dotted keys, duplicate keys/tables or unsupported escapes). The `rust-toolchain.toml`/`mise.toml` pin readers are a separate read-only TOML surface: they tolerate unrelated valid TOML (for example a `components` array), return only string values at the requested path, and grant no authority. Strict-parser diagnostics are fail-closed categories, not byte-identical legacy messages: duplicate keys/tables and unterminated strings have dedicated errors, other malformed TOML maps to `InvalidLine`. Cargo.lock `[[package]]` and vendored-manifest parsing in `dependency_broker.rs` remains a separate closed parser on the dependency-acquisition boundary; it accepts arrays of tables and is not the configuration path changed here. RustSec: no crate advisory for `toml`; `cargo audit` remains authoritative. Lock closure: `toml_parser` 1.1.6, `serde_spanned` 1.1.3 and `toml_writer` 1.2.0 are MIT/Apache-2.0, MSRV 1.85; `toml_writer` remains an inactive optional dependency. |
| CLI parsing | `clap` 4.6.9 (MSRV 1.85, MIT OR Apache-2.0) | **ADOPTED (factory-cli)** | Replaces the hand-written `factory-cli` argument parser with a real command/argument tree while preserving help text, exit code 2 for usage errors and caller-facing messages. No color/derive features; the installed product runtime and topology are unchanged. RustSec: no crate advisory for `clap`. Lock closure: `clap_builder` 4.6.7 and `clap_lex` 1.1.2, both MIT OR Apache-2.0, MSRV 1.85; no derive/color/suggestion features are enabled. |
| Nix/SemVer version constraints | `semver`, `globset` | **REJECTED_WITH_REASON** | Factory version rules are not SemVer ranges: a package version is an exact value or a numeric dotted prefix matched only at a dot boundary, and Nix inputs must be exact commit ids. `semver` would accept `^`, `~`, wildcards and range syntaxes that the contract rejects; glob matching would accept wildcard prefixes. Replacing the deterministic matchers would widen accepted inputs, so they remain first-party and are covered by negative tests. |
| Office codegen | React/TypeScript toolchain (owned by the Office track) | **OUT_OF_SCOPE** | Not touched by this dependency slice; Office codegen and its parity evidence remain owned by the Office track. |
| OCI specs | `oci-spec` | **DEFER** | Normal Podman operations express current needs; revisit only for direct OCI spec manipulation. |

## Follow-up gates

- **2026-11-25 GitHub update:** `octocrab` 0.54.9 was evaluated for bounded
  token/repository reads and rejected. Its extra-headers layer always emits
  `User-Agent: octocrab` before caller headers, and `build_with_reqwest`
  duplicates rather than replaces the required values. All GitHub operations now
  use the single reqwest 0.13 alias `reqwest_rmcp` with exactly one
  `Accept: application/vnd.github+json` (or `application/vnd.github.diff` for the
  diff read), `X-GitHub-Api-Version: 2022-11-28` and
  `User-Agent: software-factory-core` per request. The octocrab dependency, its
  `cargo-platform 0.3.2` lock pin and the now-unused `http-body`/`http-body-util`
  direct dependencies are removed. This change adds no `aws-lc`/`cmake`
  dependency; the integration graph already contains `aws-lc-rs`, `aws-lc-sys`
  and `cmake` through other dependencies.
- Lock closure for this increment adds `clap`, `clap_builder`, `clap_lex`, `toml`, `toml_parser`, `toml_writer`, `serde_spanned` and the first-party `factory-sqlx`; it updates `toml_parser` 1.1.5 -> 1.1.6. The only other lock adjustment is Windows-only `windows-sys` edge unification for `errno`, `mio` and `rustix` to the already-present 0.61.2; no package version changed for those crates and the Linux build inputs are unaffected.
- Podman client spike must prove explicit rootless endpoint selection, no rootful/Docker fallback, resource/mount/network controls, cancellation and orphan reconciliation before replacing the CLI.
- Git library migration must preserve exact commit/tree/parent identity, worktree cleanup, symlink/gitlink rejection and hardened config semantics.
- Structured output must be exercised against the actual installed Codex/OpenCode schema capabilities before a live turn; no paid session is authorized here.
- Windows support for every selected library/command remains `NOT_TESTED`.
