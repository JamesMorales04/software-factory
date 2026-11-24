# SQLx compile-time and offline query metadata

**Status:** normative for persistence query verification. Read with [Rust standards](rust-standards.md) §11 and [dependency selection](dependency-selection.md).

## Decision

The workspace keeps the pinned `sqlx-core` + `sqlx-sqlite` + `sqlx-macros`
0.8.6 dependencies and does **not** adopt the `sqlx` meta-crate. The
meta-crate would pull unused MySQL/PostgreSQL backends and their dependency
surface, including the unpatched RSA advisory already avoided by the current
decision.

Compile-time query macros still require a crate named `sqlx` in the invoking
crate's extern prelude because SQLx macros expand to `::sqlx::...` paths.
`vendor/sqlx-facade` is a first-party, ~100-line compatibility facade:

- it re-exports the pinned `sqlx-core` API under the dependency name `sqlx`;
- it re-exports `sqlx-sqlite` as `sqlx::sqlite`;
- it exposes the hidden macro helpers (`__query_with_result`,
  `__query_scalar_with_result`) and the `sqlx-macros` proc macros;
- it defines the `query!`/`query_as!`/`query_scalar!`/file variants.

The facade contains no Factory authority, policy or persistence logic. It is
not vendored third-party source and must not grow product behavior.

## Metadata pipeline (Compose-canonical)

SQLx offline metadata is generated and checked only inside the pinned
development image. The host does not need Rust, Cargo, SQLx CLI or SQLite
tooling.

```sh
# Check the committed metadata against a freshly migrated disposable database.
podman compose --profile sqlx -f compose.yaml -f compose.dev.yaml \
  run --rm --no-deps sqlx-metadata

# Regenerate after an intentional query/schema change, then review the diff.
podman compose --profile sqlx -f compose.yaml -f compose.dev.yaml \
  run --rm --no-deps sqlx-metadata bash scripts/ci/sqlx-offline.sh prepare
```

The underlying script is [`scripts/ci/sqlx-offline.sh`](../../scripts/ci/sqlx-offline.sh).
It:

1. creates a disposable SQLite database under `$TMPDIR`;
2. runs the versioned `migrations/` against it;
3. runs `cargo sqlx prepare --workspace` (or `--check`) with `--all-targets`
   and the repository's `factory-native/test-support` feature, so the
   feature-gated test targets compile under the same seam as the test gate;
4. removes the disposable database on exit.

`cargo xtask sqlx-check` and `cargo xtask sqlx-prepare` are aliases for the
same script and are available when the xtask is run inside the development
image. `cargo xtask check-container` runs the check gate.

The SQLx CLI touches source-file mtimes to force macro re-expansion during
preparation. It does not modify file contents in check mode; the generated
comparison data is written under the target directory.

The committed metadata lives in the workspace-root `.sqlx/` directory. It is
build-time evidence of SQL shape, parameter count and column nullability. It
is **not** runtime authorization or acceptance evidence.

Product image builds set `SQLX_OFFLINE=true` and copy `.sqlx/`, so a missing or
stale entry fails the image build instead of silently connecting to a database.

## Drift and static negatives

- A changed query string without regenerated metadata fails compilation or
  `sqlx-check` (hash/file mismatch).
- A schema change that invalidates a query's columns, types or nullability
  fails `sqlx-check` against the migrated disposable schema.
- A wrong parameter count or an unknown column fails compilation of the macro.
- A missing `.sqlx` entry fails compilation with an instruction to run
  `cargo sqlx prepare`.
- Removing a migration without regenerating metadata is detected by the same
  check.

These are build-time checks. They do not replace migration tests, integration
tests, independent verification or the Quality Gate.

## Query eligibility

Use a compile-time macro when the SQL text is stable and the result shape is
mechanically knowable:

- integrity-critical reads and writes;
- security/authorization-adjacent persistence;
- scheduler, lease and accounting projections;
- any query where a column/type/nullability mistake would be a security or
  data-integrity defect.

Use runtime-typed SQL only for a **legitimate dynamic** case:

- the SQL text is composed from reviewed constants or a closed set of
  fragments, never from request or model input;
- or the shape genuinely depends on runtime configuration and a macro would
  require duplicating the query.

Dynamic SQL must have equivalent validation: the dynamic input is a closed
enum/constant set, the query is parameterized, and tests cover each variant. A
dynamic SQL string must never be assembled from user, model, provider or
network data.

## Current conversion

The first converted modules are the scheduler projection, access-revocation
fence and runtime-settings reads/writes:

- `native/src/db/agentic_operations.rs`
- `native/src/db/access_revocation.rs`
- `native/src/db/runtime_settings.rs`

The accounting aggregation helper keeps its streaming `u128` fold but accepts
only `&'static str` SQL and `&'static [&'static str]` column names, so its
dynamic-looking boundary is compile-time restricted.

## Remaining static conversion plan

The remaining runtime-typed sites are converted incrementally, module by
module, without changing SQL semantics or the database schema:

1. Simple single-table projections (projects, events, lifecycle reads).
2. Provider-session and model-call accounting reads where the projection is
   stable.
3. Quality/gate receipt reads and writes.
4. Complex composed-constant projections (`CAMPAIGN_EFFECTIVE_STATUS_SQL`,
   provider-settings column lists, dynamic test-table loops) after each is
   either inlined into a literal macro query or explicitly justified as a
   closed dynamic variant.

A module is not converted merely to raise a count. The test is whether the
static shape is knowable and the conversion reduces a real defect class.

## Schema and runtime invariants

- No migration is added or changed by this pipeline.
- No database file used by a real Core instance is opened.
- SQLite WAL, busy timeout, writer serialization and transaction rules are
  unchanged.
- Core remains the sole owner of authoritative state, budgets, authorization,
  leases and acceptance.

## Failure handling

- `BLOCKED` if SQLx CLI 0.8.6 is unavailable; do not install host tooling.
- A failed `sqlx-check` is a real failure; do not delete `.sqlx` or set
  `SQLX_OFFLINE=true` to make it pass.
- Never commit a `.sqlx` directory generated against a hand-edited database or
  a schema that does not match `migrations/`.
