//! Version- and schema-gated preflight for the 0045 provider-turn rebuild.
//!
//! Migration `0045_subscription_provider_turn_cost.sql` replaces
//! `provider_turn_reservations` with a `DROP TABLE` + rename. With SQLite
//! foreign keys enabled, that drop fails while
//! `provider_turn_egress_requests` or `provider_turn_ledger_requests` still
//! hold rows that reference the parent, and SQLx stops at 0045. Migration 0046
//! already rebuilds both child tables with their canonical constraints, but it
//! never runs if 0045 fails.
//!
//! This preflight only removes the child-to-parent foreign keys so the
//! canonical migrator can apply 0045 and then 0046. It is deliberately
//! narrow:
//!
//! * it acts only while 0045 has not been recorded as applied;
//! * it verifies the known pre-0045 child layout and refuses unknown children;
//! * it runs in one `BEGIN IMMEDIATE` transaction with a version re-read;
//! * it never edits a migration, never writes `_sqlx_migrations` and never
//!   touches the parent table or `inference_reservations`.
//!
//! Migration 0046 remains the only source of the final child schema. The
//! preflight is an intermediate state that exists only between its commit and
//! the migrator's 0045/0046 transactions.

use sqlx::transaction::Transaction;
use sqlx_sqlite::{Sqlite, SqliteConnection, SqlitePool};

use super::Error;

const PARENT: &str = "provider_turn_reservations";
const EGRESS: &str = "provider_turn_egress_requests";
const LEDGER: &str = "provider_turn_ledger_requests";
const PARENT_SUBSCRIPTION_ARTIFACT: &str = "provider_turn_reservations_subscription";

const EGRESS_UPGRADE: &str = "provider_turn_egress_requests_upgrade0045";
const LEDGER_UPGRADE: &str = "provider_turn_ledger_requests_upgrade0045";

const EGRESS_COLUMNS: &[&str] = &[
    "request_id",
    "reservation_id",
    "sequence",
    "actual_request_sha256",
    "model",
    "path",
    "body_bytes",
    "created_at",
];

const LEDGER_COLUMNS: &[&str] = &[
    "reservation_id",
    "sequence",
    "ledger_reservation_id",
    "created_at_ms",
];

/// Deterministic record of which known child tables still need their
/// intermediate (foreign-key-free) rebuild.
#[derive(Clone, Copy, Debug, Default)]
struct RebuildPlan {
    egress: bool,
    ledger: bool,
}

impl RebuildPlan {
    fn any(self) -> bool {
        self.egress || self.ledger
    }
}

/// Prepare a pre-0045 database for the canonical migrator.
///
/// A database without SQLx migration history, a database where 0045 is already
/// recorded, and a database whose child tables no longer reference the parent
/// are all left untouched. A dirty migration history fails closed.
pub(super) async fn prepare(pool: &SqlitePool) -> Result<(), Error> {
    {
        let mut connection = pool.acquire().await?;
        let connection = &mut *connection;
        if !migrations_table_exists(&mut *connection).await? {
            return Ok(());
        }
        reject_dirty_migrations(&mut *connection).await?;
        if migration_45_applied(&mut *connection).await? {
            return Ok(());
        }
        if !inspect(&mut *connection).await?.any() {
            return Ok(());
        }
    }

    // `BEGIN IMMEDIATE` acquires the write lock before the version re-read, so
    // two concurrent opens cannot both decide to rebuild from the same state.
    let mut transaction = pool.begin_with("BEGIN IMMEDIATE").await?;
    let outcome = prepare_locked(&mut transaction).await;
    match outcome {
        Ok(()) => {
            transaction.commit().await?;
            Ok(())
        }
        Err(error) => {
            let _ = transaction.rollback().await;
            Err(error)
        }
    }
}

async fn prepare_locked(transaction: &mut Transaction<'_, Sqlite>) -> Result<(), Error> {
    let connection = &mut **transaction;
    reject_dirty_migrations(&mut *connection).await?;
    if migration_45_applied(&mut *connection).await? {
        return Ok(());
    }
    let plan = inspect(&mut *connection).await?;
    if !plan.any() {
        return Ok(());
    }

    if plan.egress {
        rebuild_egress(&mut *connection).await?;
    }
    injected_failure("after_egress")?;
    if plan.ledger {
        rebuild_ledger(&mut *connection).await?;
    }

    let remaining = inspect(&mut *connection).await?;
    if remaining.any() {
        return Err(upgrade_error(
            "child tables still reference provider_turn_reservations after the preflight",
        ));
    }
    let (violations,): (i64,) =
        sqlx::query_as::query_as("SELECT COUNT(*) FROM pragma_foreign_key_check")
            .fetch_one(connection)
            .await?;
    if violations != 0 {
        // This is a whole-database count, not a preflight delta. A violation
        // may predate the repair, so the diagnostic must not blame the rebuild.
        return Err(upgrade_error(format!(
            "database has {violations} foreign key violation(s); refusing automatic repair"
        )));
    }
    Ok(())
}

async fn migrations_table_exists(connection: &mut SqliteConnection) -> Result<bool, Error> {
    let row: Option<(i64,)> = sqlx::query_as::query_as(
        "SELECT 1 FROM sqlite_schema WHERE type = 'table' AND name = '_sqlx_migrations'",
    )
    .fetch_optional(connection)
    .await?;
    Ok(row.is_some())
}

async fn reject_dirty_migrations(connection: &mut SqliteConnection) -> Result<(), Error> {
    let dirty: Option<(i64,)> = sqlx::query_as::query_as(
        "SELECT version FROM _sqlx_migrations WHERE success = 0 ORDER BY version LIMIT 1",
    )
    .fetch_optional(connection)
    .await?;
    match dirty {
        Some((version,)) => Err(upgrade_error(format!(
            "database has a failed migration {version}; refusing automatic preflight"
        ))),
        None => Ok(()),
    }
}

async fn migration_45_applied(connection: &mut SqliteConnection) -> Result<bool, Error> {
    let row: Option<(i64,)> = sqlx::query_as::query_as(
        "SELECT version FROM _sqlx_migrations WHERE version >= 45 AND success = 1 LIMIT 1",
    )
    .fetch_optional(connection)
    .await?;
    Ok(row.is_some())
}

/// Inspect the actual schema. Any child table that references the parent must
/// be one of the two known pre-0045 children with the expected columns;
/// everything else fails closed rather than being guessed at.
async fn inspect(connection: &mut SqliteConnection) -> Result<RebuildPlan, Error> {
    let tables: Vec<(String,)> = sqlx::query_as::query_as(
        "SELECT name FROM sqlite_schema
         WHERE type = 'table' AND name NOT LIKE 'sqlite_%'
         ORDER BY name",
    )
    .fetch_all(&mut *connection)
    .await?;

    let mut plan = RebuildPlan::default();
    for (table,) in tables {
        if table == PARENT {
            continue;
        }
        if table == PARENT_SUBSCRIPTION_ARTIFACT {
            return Err(upgrade_error(format!(
                "database contains a partial 0045 artifact table {PARENT_SUBSCRIPTION_ARTIFACT}; \
                 refusing automatic repair"
            )));
        }
        if !references_parent(&mut *connection, &table).await? {
            continue;
        }
        match table.as_str() {
            EGRESS => {
                require_columns(&mut *connection, EGRESS, EGRESS_COLUMNS).await?;
                plan.egress = true;
            }
            LEDGER => {
                require_columns(&mut *connection, LEDGER, LEDGER_COLUMNS).await?;
                plan.ledger = true;
            }
            other => {
                return Err(upgrade_error(format!(
                    "unexpected child table {other} references {PARENT}; \
                     refusing automatic repair"
                )));
            }
        }
    }
    Ok(plan)
}

async fn references_parent(connection: &mut SqliteConnection, table: &str) -> Result<bool, Error> {
    let sql = format!(
        "SELECT \"table\" FROM pragma_foreign_key_list({}) WHERE \"table\" = {}",
        sql_string_literal(table),
        sql_string_literal(PARENT)
    );
    let row: Option<(String,)> = sqlx::query_as::query_as(&sql)
        .fetch_optional(&mut *connection)
        .await?;
    Ok(row.is_some())
}

async fn require_columns(
    connection: &mut SqliteConnection,
    table: &str,
    expected: &[&str],
) -> Result<(), Error> {
    let sql = format!(
        "SELECT name FROM pragma_table_info({}) ORDER BY cid",
        sql_string_literal(table)
    );
    let columns: Vec<(String,)> = sqlx::query_as::query_as(&sql)
        .fetch_all(&mut *connection)
        .await?;
    let actual: Vec<&str> = columns.iter().map(|(name,)| name.as_str()).collect();
    if actual != expected {
        return Err(upgrade_error(format!(
            "unexpected column layout for {table}: expected {expected:?}, found {actual:?}"
        )));
    }
    Ok(())
}

/// Rebuild one child table without the foreign key to the parent. Every other
/// column, constraint and index is preserved; 0046 restores the canonical
/// child schema immediately afterwards.
async fn rebuild_egress(connection: &mut SqliteConnection) -> Result<(), Error> {
    let before = count_rows(&mut *connection, EGRESS).await?;
    sqlx::query::query(&format!(
        "CREATE TABLE {EGRESS_UPGRADE} (
           request_id TEXT PRIMARY KEY,
           reservation_id TEXT NOT NULL,
           sequence INTEGER NOT NULL CHECK (sequence >= 0),
           actual_request_sha256 TEXT NOT NULL,
           model TEXT NOT NULL,
           path TEXT NOT NULL,
           body_bytes INTEGER NOT NULL CHECK (body_bytes >= 0),
           created_at TEXT NOT NULL,
           UNIQUE(reservation_id, sequence)
         )"
    ))
    .execute(&mut *connection)
    .await?;
    sqlx::query::query(&format!(
        "INSERT INTO {EGRESS_UPGRADE}
           (request_id,reservation_id,sequence,actual_request_sha256,model,path,body_bytes,created_at)
         SELECT request_id,reservation_id,sequence,actual_request_sha256,model,path,body_bytes,created_at
         FROM {EGRESS}"
    ))
    .execute(&mut *connection)
    .await?;
    sqlx::query::query(&format!("DROP TABLE {EGRESS}"))
        .execute(&mut *connection)
        .await?;
    sqlx::query::query(&format!("ALTER TABLE {EGRESS_UPGRADE} RENAME TO {EGRESS}"))
        .execute(&mut *connection)
        .await?;
    sqlx::query::query(&format!(
        "CREATE INDEX IF NOT EXISTS provider_turn_egress_reservation_idx
           ON {EGRESS}(reservation_id, sequence)"
    ))
    .execute(&mut *connection)
    .await?;
    let after = count_rows(&mut *connection, EGRESS).await?;
    if before != after {
        return Err(upgrade_error(format!(
            "egress row count changed during preflight: {before} -> {after}"
        )));
    }
    Ok(())
}

async fn rebuild_ledger(connection: &mut SqliteConnection) -> Result<(), Error> {
    let before = count_rows(&mut *connection, LEDGER).await?;
    sqlx::query::query(&format!(
        "CREATE TABLE {LEDGER_UPGRADE} (
           reservation_id TEXT NOT NULL,
           sequence INTEGER NOT NULL CHECK (sequence >= 0),
           ledger_reservation_id TEXT NOT NULL UNIQUE
             REFERENCES inference_reservations(id) ON DELETE RESTRICT,
           created_at_ms INTEGER NOT NULL CHECK (created_at_ms > 0),
           PRIMARY KEY (reservation_id, sequence)
         )"
    ))
    .execute(&mut *connection)
    .await?;
    sqlx::query::query(&format!(
        "INSERT INTO {LEDGER_UPGRADE}
           (reservation_id,sequence,ledger_reservation_id,created_at_ms)
         SELECT reservation_id,sequence,ledger_reservation_id,created_at_ms
         FROM {LEDGER}"
    ))
    .execute(&mut *connection)
    .await?;
    sqlx::query::query(&format!("DROP TABLE {LEDGER}"))
        .execute(&mut *connection)
        .await?;
    sqlx::query::query(&format!("ALTER TABLE {LEDGER_UPGRADE} RENAME TO {LEDGER}"))
        .execute(&mut *connection)
        .await?;
    let after = count_rows(&mut *connection, LEDGER).await?;
    if before != after {
        return Err(upgrade_error(format!(
            "ledger row count changed during preflight: {before} -> {after}"
        )));
    }
    Ok(())
}

async fn count_rows(connection: &mut SqliteConnection, table: &str) -> Result<i64, Error> {
    let sql = match table {
        EGRESS => "SELECT COUNT(*) FROM provider_turn_egress_requests",
        LEDGER => "SELECT COUNT(*) FROM provider_turn_ledger_requests",
        _ => {
            return Err(upgrade_error(
                "internal preflight row-count table is not a known child",
            ));
        }
    };
    let (count,): (i64,) = sqlx::query_as::query_as(sql)
        .fetch_one(&mut *connection)
        .await?;
    Ok(count)
}

/// The `db::Error` enum is matched exhaustively by the Core HTTP mapping, which
/// this repair is not allowed to edit. Reuse the existing typed `Unavailable`
/// variant with an explicit preflight prefix instead of widening that enum.
fn upgrade_error(message: impl Into<String>) -> Error {
    Error::Unavailable(format!("database upgrade preflight: {}", message.into()))
}

fn sql_string_literal(value: &str) -> String {
    format!("'{}'", value.replace('\'', "''"))
}

/// Deterministic test seam. Compiled out of release builds.
#[cfg(any(test, feature = "test-support"))]
static FAIL_AFTER_EGRESS: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

#[cfg(any(test, feature = "test-support"))]
pub(super) fn set_test_failure_after_egress(fail: bool) {
    FAIL_AFTER_EGRESS.store(fail, std::sync::atomic::Ordering::SeqCst);
}

#[cfg(any(test, feature = "test-support"))]
fn injected_failure(point: &str) -> Result<(), Error> {
    if point == "after_egress" && FAIL_AFTER_EGRESS.load(std::sync::atomic::Ordering::SeqCst) {
        return Err(upgrade_error(format!(
            "injected preflight failure at {point}"
        )));
    }
    Ok(())
}

#[cfg(not(any(test, feature = "test-support")))]
fn injected_failure(_point: &str) -> Result<(), Error> {
    Ok(())
}
