# Subscription provider-turn upgrade (migration 0045) repair

## Status

Deterministic persistence repair for databases created before migration
`0045_subscription_provider_turn_cost.sql`. It does not edit any migration, does
not write `_sqlx_migrations`, and does not change migration checksums. Evidence
for the exact candidate is recorded at the end of this document.

## Problem

Migration `0045_subscription_provider_turn_cost.sql` replaces
`provider_turn_reservations` with:

1. `CREATE TABLE provider_turn_reservations_subscription ...`
2. `INSERT ... SELECT` from the old table,
3. `DROP TABLE provider_turn_reservations`,
4. `ALTER TABLE ... RENAME TO provider_turn_reservations`.

Two child tables reference the parent:

- `provider_turn_egress_requests` (migration `0021`) with
  `reservation_id REFERENCES provider_turn_reservations(reservation_id)`;
- `provider_turn_ledger_requests` (migration `0037`) with the same reference.

SQLx enables `PRAGMA foreign_keys=ON`. In SQLite, `DROP TABLE` performs an
implicit `DELETE FROM`, so it fails with `FOREIGN KEY constraint failed` while
a child row still references a parent row. SQLx stops at 0045; migration
`0046_admission_review_repairs.sql` (which already rebuilds both child tables
with their canonical constraints) never runs.

`PRAGMA defer_foreign_keys=ON` does not help, and editing 0045 would change its
checksum and break databases that already recorded it.

## Contract

The repair is a preflight that runs in `Database::open` before the canonical
`migrate!("../migrations")`:

- It acts only when `_sqlx_migrations` exists, has no failed migration, and has
  no successful migration with version >= 45.
- It inspects the actual schema. Only the two known pre-0045 child tables may
  reference the parent; any other referencing table, a partial
  `provider_turn_reservations_subscription` table, or an unexpected child
  column layout fails closed with a typed `Error::Unavailable` diagnostic
  prefixed `database upgrade preflight: ...`.
- It rebuilds each known child table without the foreign key to the parent,
  preserving every column, row, primary key, unique constraint and the
  `provider_turn_egress_reservation_idx` index. It never touches the parent
  table or `inference_reservations`.
- It runs inside one `BEGIN IMMEDIATE` transaction and re-reads the migration
  state inside the transaction, so concurrent opens cannot both rebuild from
  the same state. Any error rolls the whole preflight back.
- It is idempotent: once the child-to-parent foreign keys are gone, a second
  open is a no-op; a crash before the commit leaves the database at v44.
- It commits before the canonical migrator runs. A crash after that commit and
  before 0045 leaves a v44 database whose two child tables temporarily have no
  parent foreign key. The next `Database::open` completes 0045 and 0046; there
  is no silent acceptance. If a row is written into that weak window, 0046
  fails closed with `FOREIGN KEY constraint failed`; preserve and inspect the
  database rather than deleting rows.

After the preflight commits, the canonical migrator applies 0045 and 0046 and
records their real checksums. Migration 0046 remains the only source of the
final child schema: it drops and recreates both child tables with their
canonical foreign keys, indexes and checks, and copies every row back.

## What is deliberately not done

- No historical migration is edited and no migration checksum is written or
  forged.
- No alternate migrator, SQLite wrapper crate or new dependency is introduced.
- No table is dropped or recreated outside the two known child tables.
- No foreign-key enforcement is disabled globally. Foreign keys stay enabled
  for the connection; only the two intermediate child tables temporarily omit
  the parent reference, and 0046 restores it in the same upgrade.
- No owner database is opened by the tests; they use temporary databases only.

## Office impact

Impact: none. This is an internal persistence repair with no user-facing route,
control, form, state or action. No Office projection, parity matrix entry or
capability registry change is required.

## Operational guidance

- Back up the SQLite database (including its `-wal`/`-shm` files) before the
  first start of a build that contains this repair. A copied database file
  without its WAL is not a backup.
- A v44 database with populated egress or ledger rows is the target. A fresh
  database and a database already at v45 or later skip the preflight.
- If the preflight fails closed, do not delete rows to make it pass. Read the
  `database upgrade preflight: ...` diagnostic, preserve the database and
  escalate. The message names the unexpected table or the failed migration; it
  does not contain row payloads. A whole-database `foreign_key_check` count is
  also reported as `database has N foreign key violation(s)`; such a violation
  may predate this repair and is not attributed to the rebuild.
- A crash after the preflight commit and before 0045 leaves a v44 database with
  the two child tables temporarily lacking the parent foreign key. The next
  `Database::open` completes 0045/0046. If a row was written into that weak
  window, 0046 fails closed; preserve and inspect the database.
- Concurrent opens: the preflight itself is serialized, but the SQLx-SQLite
  migrator has no cross-process lock. A second process opening the same
  database during the migration window may fail closed with a busy/conflict
  error. The observed `1/2` (and the earlier `2/2`) are single bounded runs,
  not a universal guarantee; the guarantee is fail-closed and sequential
  recovery, not zero-corruption under every interleaving. Run one Core per
  database in normal operation.

## Verification

The test target is `native/tests/migration_subscription_turn_cost.rs`. It
covers:

- populated v44 -> head: preserved parent/egress/ledger rows, canonical
  checksums compared with `Migrator` (no hardcoded hashes), empty
  `foreign_key_check`, `integrity_check=ok`;
- final `sqlite_schema` and `PRAGMA foreign_key_list` compared with a clean
  canonical install;
- orphan `INSERT`/`UPDATE` rejection on both child tables, including an
  isolated ledger -> `inference_reservations` orphan with a valid parent, and a
  valid child write accepted;
- v44 without child rows, fresh install, and convergence from v45;
- idempotent second open and `max_cost_micros=0` acceptance;
- unknown child table, partial `provider_turn_reservations_subscription`
  artifact, dirty `_sqlx_migrations` row and child column drift fail closed
  without changes;
- a persisted intermediate state after the preflight commit, reopened through
  `Database::open` to head;
- a v45 database whose child tables are still weak (0045 applied, 0046 not),
  reopened through `Database::open` to head;
- a simulated rollback during 0045 and during 0046, reopened through
  `Database::open` to head;
- a pre-existing database-wide foreign-key violation fails closed with a
  diagnostic that describes the database instead of blaming the rebuild;
- injected mid-preflight failure rolls back the partial rebuild and a retry
  completes; the test-only fault seam is restored by an RAII guard;
- bounded concurrent opens and sequential recovery. The observed `1/2` (and
  the earlier `2/2` on candidate `1bbfe9d8`) are single bounded runs, not a
  universal guarantee.

Evidence for the exact candidate (commands and results) is appended below.
The Rust integration test is implementer self-test; independent verification of
the exact candidate commit remains `NOT_TESTED`.

## Current evidence (2026-11-13, base `66e1f4d1`)

An isolated SQL-level simulation of the exact intermediate DDL, followed by the
canonical 0045 and 0046 files, ran in the canonical development container with
`sqlite3` and temporary databases only:

```text
before: 1|1|1
egress fk before: provider_turn_reservations
ledger fk before: inference_reservations,provider_turn_reservations
after preflight: 1|1|1
egress fk after preflight:
after 0045/0046: 1|1|1
fk check: []
integrity: ok
egress fk final: provider_turn_reservations
ledger fk final: inference_reservations,provider_turn_reservations
schema: canonical match
foreign keys: canonical match
orphan egress insert: rejected
orphan egress update: rejected
orphan ledger insert: rejected
zero cost bound: accepted
SIMULATION_OK
```

This validates the SQL mechanism and the final canonical schema. It is
supplementary to, not a substitute for, the Rust integration test.

The Rust integration test was executed for candidate `1bbfe9d8` in the
canonical development container with a dedicated Compose project and target
volume:

```sh
PODMAN_COMPOSE_PROVIDER=/usr/bin/podman-compose \
podman compose -p factory-mig0045 -f compose.yaml -f compose.dev.yaml \
  run --rm --no-deps dev bash -c \
  'CARGO_BUILD_JOBS=2 cargo test --locked --features test-support --test migration_subscription_turn_cost -- --nocapture'
```

Result: exit `0`, `7 passed; 0 failed; 0 ignored`, `finished in 5.02s`;
the concurrent-open test observed `2/2` successful opens and sequential
recovery. The suite covers populated v44, empty-child v44, fresh install,
convergence from v45, idempotent reopen, canonical checksums against
`Migrator`, canonical final schema/foreign keys, orphan insert/update
rejection, zero cost acceptance, unknown-child fail-closed, injected
mid-preflight rollback and bounded concurrent opens.

Focused static checks also passed with `-D warnings`:

```sh
cargo clippy --locked -p factory-native --lib --test migration_subscription_turn_cost \
  --features test-support -- -D warnings
cargo clippy --locked -p factory-native --lib --bin factory-core -- -D warnings
cargo check --locked -p factory-native --lib --bin factory-core
```

The production check compiles the library and `factory-core` without the
`test-support` feature, so the test-only fault seam is compiled out.

### Follow-up status

The follow-up change adds eight cases: persisted intermediate state after the
preflight commit, a v45 database with weak children, simulated rollback during
0045 and during 0046, partial 0045 artifact, dirty migration history, child
column drift and a pre-existing database-wide foreign-key violation. It also
isolates the ledger -> `inference_reservations` orphan, restores the fault seam
with an RAII guard, and corrects the error-variant wording. All fifteen tests
were executed for this checkpoint in the canonical development container with
its own Compose project and target volume:

```sh
PODMAN_COMPOSE_PROVIDER=/usr/bin/podman-compose \
podman compose -p factory-mig0045-r2 -f compose.yaml -f compose.dev.yaml \
  run --rm --no-deps dev bash -c \
  'cargo fmt --check && \
   CARGO_BUILD_JOBS=2 cargo test --locked --features test-support --test migration_subscription_turn_cost -- --nocapture && \
   CARGO_BUILD_JOBS=2 cargo clippy --locked -p factory-native --lib --test migration_subscription_turn_cost --features test-support -- -D warnings && \
   CARGO_BUILD_JOBS=2 cargo clippy --locked -p factory-native --lib --bin factory-core -- -D warnings && \
   CARGO_BUILD_JOBS=2 cargo check --locked -p factory-native --lib --bin factory-core'
```

Result: exit `0`; `cargo fmt --check` passed; `15 passed; 0 failed; 0 ignored`,
`finished in 9.16s`; the concurrent-open test observed `1/2` successful opens
and sequential recovery to head. The focused clippy checks for the test target
and `factory-core` passed with `-D warnings`, and the production `cargo check`
(without `test-support`) passed. Evidence:
`…/desarrollo/evidencia/0045-seguimiento-r2-20261115T1844Z/run-01/rust-target.log`.

These are implementer self-test results for the checkpoint commit that contains
this document. They are not independent verification and not production
acceptance.

### Scope of this evidence

This is implementer self-test evidence, not independent verification and not
production acceptance. No real provider inference, Compose campaign, browser
journey or owner database was exercised. Independent verification of the exact
candidate commit remains pending. The candidate commit is the commit that
contains this file; the handoff records its full SHA.

No migration file, `_sqlx_migrations` row or checksum was edited; no owner
database was opened.
