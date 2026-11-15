//! Upgrade evidence for migration 0045.
//!
//! A populated migration-0044 database (one parent provider-turn reservation
//! plus one egress row and one ledger row) must open through the canonical
//! migrator. The version/schema-gated preflight removes the child-to-parent
//! foreign keys so 0045 can rebuild the parent; 0046 then restores the
//! canonical child schema and copies every row back.
//!
//! The suite covers the populated and empty v44 upgrades, fresh installs,
//! convergence from v45, idempotent reopen, fail-closed diagnostics for an
//! unknown child table, a partial 0045 artifact, dirty migration history and
//! child column drift, rollback of a partially executed preflight, simulated
//! crashes during 0045/0046, the persisted intermediate and v45-weak states,
//! a pre-existing database-wide foreign-key violation, restored foreign keys
//! (including rejected orphan writes) and bounded concurrent opens. It uses
//! only temporary databases and never the owner's database.

use std::path::{Path, PathBuf};
use std::time::Duration;

use factory_native::db::Database;
use sqlx_sqlite::{SqliteConnectOptions, SqliteJournalMode, SqlitePool, SqlitePoolOptions};

/// Serializes tests because the injected-failure seam is process-global and
/// because several tests exercise the same on-disk migration path.
static TEST_LOCK: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

const NOW: &str = "2026-11-13T00:00:00Z";
const NOW_MS: i64 = 1_762_992_000_000;

fn migrations_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../migrations")
}

fn unique_root(label: &str) -> PathBuf {
    std::env::temp_dir().join(format!(
        "factory-migration-0045-{label}-{}-{}",
        std::process::id(),
        uuid::Uuid::new_v4()
    ))
}

fn copy_migrations(destination: &Path, max_version: i64) {
    std::fs::create_dir_all(destination).unwrap();
    for entry in std::fs::read_dir(migrations_root()).unwrap() {
        let entry = entry.unwrap();
        let name = entry.file_name();
        let name = name.to_string_lossy();
        let version = name
            .split('_')
            .next()
            .and_then(|value| value.parse::<i64>().ok())
            .unwrap_or_default();
        if version > 0 && version <= max_version && name.ends_with(".sql") {
            std::fs::copy(entry.path(), destination.join(name.as_ref())).unwrap();
        }
    }
}

async fn open_pool(path: &Path) -> SqlitePool {
    SqlitePoolOptions::new()
        .max_connections(1)
        .connect_with(
            SqliteConnectOptions::new()
                .filename(path)
                .create_if_missing(true)
                .journal_mode(SqliteJournalMode::Wal)
                .foreign_keys(true)
                .busy_timeout(Duration::from_secs(5)),
        )
        .await
        .unwrap()
}

async fn build_schema(root: &Path, max_version: i64) -> PathBuf {
    let migrations = root.join(format!("migrations-{max_version}"));
    copy_migrations(&migrations, max_version);
    let database = root.join("factory.sqlite");
    let pool = open_pool(&database).await;
    sqlx::migrate::Migrator::new(migrations.as_path())
        .await
        .unwrap()
        .run(&pool)
        .await
        .unwrap();
    pool.close().await;
    restrict_database_permissions(&database);
    database
}

#[cfg(unix)]
fn restrict_database_permissions(path: &Path) {
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600)).unwrap();
}

#[cfg(not(unix))]
fn restrict_database_permissions(_path: &Path) {}

/// Apply canonical migrations up to `max_version` on an existing database.
/// The canonical `Migrator` records the real version and checksum, so this can
/// persist a v45 database without forging `_sqlx_migrations`.
async fn apply_canonical_migrations(root: &Path, pool: &SqlitePool, max_version: i64) {
    let migrations = root.join(format!("migrations-{max_version}"));
    copy_migrations(&migrations, max_version);
    sqlx::migrate::Migrator::new(migrations.as_path())
        .await
        .unwrap()
        .run(pool)
        .await
        .unwrap();
}

async fn build_v44(root: &Path, with_children: bool) -> PathBuf {
    let database = build_schema(root, 44).await;
    let pool = open_pool(&database).await;
    seed_fixture(&pool, with_children).await;
    pool.close().await;
    database
}

async fn seed_fixture(pool: &SqlitePool, with_children: bool) {
    let hash = |byte: char| byte.to_string().repeat(64);
    let statements = vec![
        format!(
            "INSERT INTO projects(id,repository,base_commit,created_at)
             VALUES ('p','/fixture','b','{NOW}')"
        ),
        format!(
            "INSERT INTO actions(id,project_id,objective,provider,model,risk,status,objective_sha256,created_at)
             VALUES ('a','p','o','opencode-go','deepseek-v4.1-flash','R0','HUMAN_REQUIRED','{}','{NOW}')",
            hash('a')
        ),
        format!(
            "INSERT INTO campaigns(id,action_id,status,created_at)
             VALUES ('c','a','AUTHORIZED','{NOW}')"
        ),
        format!(
            "INSERT INTO runs(id,campaign_id,status,created_at)
             VALUES ('r','c','RUNNING','{NOW}')"
        ),
        format!(
            "INSERT INTO attempts(id,run_id,status,created_at)
             VALUES ('t','r','LEASED','{NOW}')"
        ),
        format!(
            "INSERT INTO provider_sessions
               (session_record_id,attempt_id,worker_id,generation,provider,model,
                provider_mode,state,created_at,updated_at)
             VALUES ('s','t','w',1,'opencode-go','deepseek-v4.1-flash',
                     'SUBSCRIPTION','ACTIVE','{NOW}','{NOW}')"
        ),
        format!(
            "INSERT INTO inference_envelopes
               (id,request_id,project_id,currency,state,authorized_micros,
                authorization_revision,created_at_ms)
             VALUES ('e','req','p','USD','ACTIVE',1000000,1,{NOW_MS})"
        ),
        format!(
            "INSERT INTO inference_reservations
               (id,envelope_id,operation_id,idempotency_key,request_sha256,role,
                authorization_revision,scope_sha256,principal_id,provider,model,
                pricing_revision,pricing_snapshot_json,upper_bound_micros,state,
                expires_at_ms,created_at_ms,updated_at_ms)
             VALUES ('lr','e','op','idem','{}','LEAD',1,'{}','owner','opencode-go',
                     'deepseek-v4.1-flash','rev1','{{}}',1000,'RESERVED',
                     {},{NOW_MS},{NOW_MS})",
            hash('b'),
            hash('c'),
            NOW_MS + 60_000
        ),
        format!(
            "INSERT INTO provider_turn_reservations
               (reservation_id,session_record_id,attempt_id,generation,provider,model,
                max_input_tokens,max_output_tokens,max_total_tokens,max_cost_micros,
                request_sha256,state,expires_at_ms,created_at,updated_at,
                actual_request_sha256,max_requests,requests_bound,ledger_reservation_id)
             VALUES ('ptr','s','t',1,'opencode-go','deepseek-v4.1-flash',100,100,200,1,
                     '{}','RESERVED',{},'{NOW}','{NOW}','',1,1,'lr')",
            hash('d'),
            NOW_MS + 60_000
        ),
    ];
    for statement in statements {
        sqlx::query::query(&statement).execute(pool).await.unwrap();
    }
    if with_children {
        sqlx::query::query(&format!(
            "INSERT INTO provider_turn_egress_requests
               (request_id,reservation_id,sequence,actual_request_sha256,model,path,body_bytes,created_at)
             VALUES ('er','ptr',0,'{}','deepseek-v4.1-flash','/v1/chat/completions',42,'{NOW}')",
            hash('e')
        ))
        .execute(pool)
        .await
        .unwrap();
        sqlx::query::query(&format!(
            "INSERT INTO provider_turn_ledger_requests
               (reservation_id,sequence,ledger_reservation_id,created_at_ms)
             VALUES ('ptr',0,'lr',{NOW_MS})"
        ))
        .execute(pool)
        .await
        .unwrap();
    }
}

async fn assert_head(pool: &SqlitePool) {
    let root = migrations_root();
    let migrator = sqlx::migrate::Migrator::new(root.as_path()).await.unwrap();
    let applied: Vec<(i64, Vec<u8>, bool)> = sqlx::query_as::query_as(
        "SELECT version, checksum, success FROM _sqlx_migrations ORDER BY version",
    )
    .fetch_all(pool)
    .await
    .unwrap();
    let expected: Vec<(i64, Vec<u8>)> = migrator
        .iter()
        .map(|migration| (migration.version, migration.checksum.to_vec()))
        .collect();
    assert_eq!(applied.len(), expected.len(), "applied migration count");
    for (applied, expected) in applied.iter().zip(expected.iter()) {
        assert_eq!(applied.0, expected.0, "migration version");
        assert_eq!(
            applied.1, expected.1,
            "canonical checksum for migration {}",
            expected.0
        );
        assert!(
            applied.2,
            "migration {} must be recorded as successful",
            expected.0
        );
    }
    let (integrity,): (String,) = sqlx::query_as::query_as("PRAGMA integrity_check")
        .fetch_one(pool)
        .await
        .unwrap();
    assert_eq!(integrity, "ok");
    let (violations,): (i64,) =
        sqlx::query_as::query_as("SELECT COUNT(*) FROM pragma_foreign_key_check")
            .fetch_one(pool)
            .await
            .unwrap();
    assert_eq!(violations, 0, "foreign_key_check must be empty");
}

async fn fixture_rows(pool: &SqlitePool) -> (i64, i64, i64) {
    sqlx::query_as::query_as(
        "SELECT (SELECT COUNT(*) FROM provider_turn_reservations),
                (SELECT COUNT(*) FROM provider_turn_egress_requests),
                (SELECT COUNT(*) FROM provider_turn_ledger_requests)",
    )
    .fetch_one(pool)
    .await
    .unwrap()
}

async fn assert_payload(pool: &SqlitePool) {
    let parent: (String, i64, String) = sqlx::query_as::query_as(
        "SELECT state,max_cost_micros,ledger_reservation_id
         FROM provider_turn_reservations WHERE reservation_id='ptr'",
    )
    .fetch_one(pool)
    .await
    .unwrap();
    assert_eq!(parent, ("RESERVED".into(), 1, "lr".into()));

    let egress: (String, i64, String, i64) = sqlx::query_as::query_as(
        "SELECT reservation_id,sequence,actual_request_sha256,body_bytes
         FROM provider_turn_egress_requests WHERE request_id='er'",
    )
    .fetch_one(pool)
    .await
    .unwrap();
    assert_eq!(egress, ("ptr".into(), 0, "e".repeat(64), 42));

    let ledger: (i64, String) = sqlx::query_as::query_as(
        "SELECT sequence,ledger_reservation_id
         FROM provider_turn_ledger_requests WHERE reservation_id='ptr'",
    )
    .fetch_one(pool)
    .await
    .unwrap();
    assert_eq!(ledger, (0, "lr".into()));
}

type ForeignKey = (
    i64,
    i64,
    String,
    String,
    Option<String>,
    String,
    String,
    String,
);

async fn foreign_keys(pool: &SqlitePool, table: &str) -> Vec<ForeignKey> {
    let sql = format!(
        "SELECT id, seq, \"table\", \"from\", \"to\", on_update, on_delete, \"match\"
         FROM pragma_foreign_key_list('{}') ORDER BY id, seq",
        table.replace('\'', "''")
    );
    sqlx::query_as::query_as(&sql)
        .fetch_all(pool)
        .await
        .unwrap()
}

async fn assert_restored_constraints(pool: &SqlitePool) {
    let egress = foreign_keys(pool, "provider_turn_egress_requests").await;
    assert!(
        egress
            .iter()
            .any(|key| key.2 == "provider_turn_reservations" && key.3 == "reservation_id"),
        "egress must reference the parent: {egress:?}"
    );

    let ledger = foreign_keys(pool, "provider_turn_ledger_requests").await;
    assert!(
        ledger
            .iter()
            .any(|key| key.2 == "provider_turn_reservations" && key.3 == "reservation_id"),
        "ledger must reference the parent: {ledger:?}"
    );
    assert!(
        ledger
            .iter()
            .any(|key| key.2 == "inference_reservations" && key.3 == "ledger_reservation_id"),
        "ledger must keep its inference-reservation reference: {ledger:?}"
    );

    // A foreign_key_check alone does not prove the constraints were restored:
    // orphan writes must actually be rejected. The UPDATE case only applies
    // when the fixture row exists; the empty-children upgrade has no row to
    // update and is covered by the INSERT case.
    assert!(
        sqlx::query::query(
            "INSERT INTO provider_turn_egress_requests
               (request_id,reservation_id,sequence,actual_request_sha256,model,path,body_bytes,created_at)
             VALUES ('orphan-egress','missing',0,?1,'m','/v1/chat/completions',1,?2)"
        )
        .bind("f".repeat(64))
        .bind(NOW)
        .execute(pool)
        .await
        .is_err(),
        "orphan egress insert must be rejected"
    );
    let (egress_rows,): (i64,) = sqlx::query_as::query_as(
        "SELECT COUNT(*) FROM provider_turn_egress_requests WHERE request_id='er'",
    )
    .fetch_one(pool)
    .await
    .unwrap();
    if egress_rows > 0 {
        assert!(
            sqlx::query::query(
                "UPDATE provider_turn_egress_requests SET reservation_id='missing' WHERE request_id='er'"
            )
            .execute(pool)
            .await
            .is_err(),
            "orphan egress update must be rejected"
        );
    }
    assert!(
        sqlx::query::query(
            "INSERT INTO provider_turn_ledger_requests
               (reservation_id,sequence,ledger_reservation_id,created_at_ms)
             VALUES ('missing',0,'missing-ledger',?1)"
        )
        .bind(NOW_MS)
        .execute(pool)
        .await
        .is_err(),
        "orphan ledger insert must be rejected"
    );
    // Isolate the ledger -> inference_reservations foreign key: the parent
    // reference is valid, but the ledger reservation does not exist.
    assert!(
        sqlx::query::query(
            "INSERT INTO provider_turn_ledger_requests
               (reservation_id,sequence,ledger_reservation_id,created_at_ms)
             VALUES ('ptr',1,'missing-ledger',?1)"
        )
        .bind(NOW_MS)
        .execute(pool)
        .await
        .is_err(),
        "ledger must reject an orphan inference reservation with a valid parent"
    );
    let (ledger_rows,): (i64,) = sqlx::query_as::query_as(
        "SELECT COUNT(*) FROM provider_turn_ledger_requests WHERE ledger_reservation_id='lr'",
    )
    .fetch_one(pool)
    .await
    .unwrap();
    if ledger_rows > 0 {
        assert!(
            sqlx::query::query(
                "UPDATE provider_turn_ledger_requests SET reservation_id='missing'
                 WHERE ledger_reservation_id='lr'"
            )
            .execute(pool)
            .await
            .is_err(),
            "orphan ledger update must be rejected"
        );
        assert!(
            sqlx::query::query(
                "UPDATE provider_turn_ledger_requests SET ledger_reservation_id='missing-ledger'
                 WHERE ledger_reservation_id='lr'"
            )
            .execute(pool)
            .await
            .is_err(),
            "ledger update must reject an orphan inference reservation"
        );
    }

    // The restored foreign key must still accept a valid child row.
    sqlx::query::query(
        "INSERT INTO provider_turn_egress_requests
           (request_id,reservation_id,sequence,actual_request_sha256,model,path,body_bytes,created_at)
         VALUES ('valid-egress','ptr',1,?1,'m','/v1/chat/completions',1,?2)",
    )
    .bind("f".repeat(64))
    .bind(NOW)
    .execute(pool)
    .await
    .unwrap();
    sqlx::query::query("DELETE FROM provider_turn_egress_requests WHERE request_id='valid-egress'")
        .execute(pool)
        .await
        .unwrap();
}

type SchemaObject = (String, String, String, Option<String>);

async fn schema_objects(pool: &SqlitePool) -> Vec<SchemaObject> {
    sqlx::query_as::query_as(
        "SELECT type, name, tbl_name, sql FROM sqlite_schema
         WHERE tbl_name IN ('provider_turn_reservations',
                            'provider_turn_egress_requests',
                            'provider_turn_ledger_requests')
         ORDER BY type, name",
    )
    .fetch_all(pool)
    .await
    .unwrap()
}

async fn assert_canonical_schema(pool: &SqlitePool, root: &Path) {
    let canonical = root.join("canonical.sqlite");
    let canonical_pool = open_pool(&canonical).await;
    let migrations = migrations_root();
    sqlx::migrate::Migrator::new(migrations.as_path())
        .await
        .unwrap()
        .run(&canonical_pool)
        .await
        .unwrap();
    assert_eq!(
        schema_objects(pool).await,
        schema_objects(&canonical_pool).await,
        "upgraded sqlite_schema must match a clean canonical install"
    );
    for table in [
        "provider_turn_reservations",
        "provider_turn_egress_requests",
        "provider_turn_ledger_requests",
    ] {
        assert_eq!(
            foreign_keys(pool, table).await,
            foreign_keys(&canonical_pool, table).await,
            "foreign keys for {table} must match a clean canonical install"
        );
    }
    canonical_pool.close().await;
}

async fn assert_zero_cost_bound_accepted(pool: &SqlitePool) {
    sqlx::query::query(&format!(
        "INSERT INTO provider_turn_reservations
           (reservation_id,session_record_id,attempt_id,generation,provider,model,
            max_input_tokens,max_output_tokens,max_total_tokens,max_cost_micros,
            request_sha256,state,expires_at_ms,created_at,updated_at,
            actual_request_sha256,max_requests,requests_bound,ledger_reservation_id)
         VALUES ('zero-cost','s','t',1,'opencode-go','deepseek-v4.1-flash',10,10,20,0,
                 '{}','RELEASED',{},'{NOW}','{NOW}','',1,0,NULL)",
        "0".repeat(64),
        NOW_MS + 60_000
    ))
    .execute(pool)
    .await
    .expect("the subscription schema must accept a zero cost bound");
}

async fn max_migration_version(pool: &SqlitePool) -> i64 {
    let (version,): (i64,) = sqlx::query_as::query_as("SELECT MAX(version) FROM _sqlx_migrations")
        .fetch_one(pool)
        .await
        .unwrap();
    version
}

async fn preflight_artifacts(pool: &SqlitePool) -> i64 {
    let (count,): (i64,) = sqlx::query_as::query_as(
        "SELECT COUNT(*) FROM sqlite_schema
         WHERE type='table' AND name LIKE '%upgrade0045%'",
    )
    .fetch_one(pool)
    .await
    .unwrap();
    count
}

async fn table_exists(pool: &SqlitePool, name: &str) -> bool {
    let row: Option<(i64,)> =
        sqlx::query_as::query_as("SELECT 1 FROM sqlite_schema WHERE type='table' AND name=?1")
            .bind(name)
            .fetch_optional(pool)
            .await
            .unwrap();
    row.is_some()
}

fn migration_sql(prefix: &str) -> String {
    let path = std::fs::read_dir(migrations_root())
        .unwrap()
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .find(|path| {
            path.file_name()
                .and_then(|name| name.to_str())
                .is_some_and(|name| name.starts_with(prefix) && name.ends_with(".sql"))
        })
        .expect("migration file must exist");
    std::fs::read_to_string(path).unwrap()
}

/// Persist the exact intermediate state that the production preflight leaves
/// after its `COMMIT` and before the canonical migrator runs. This is a test
/// fixture transcribed from `upgrade_subscription_turn_cost.rs`; it does not
/// write `_sqlx_migrations` and does not run the Rust preflight itself.
async fn persist_intermediate_preflight(pool: &SqlitePool) {
    let statements = [
        "CREATE TABLE provider_turn_egress_requests_upgrade0045 (
           request_id TEXT PRIMARY KEY,
           reservation_id TEXT NOT NULL,
           sequence INTEGER NOT NULL CHECK (sequence >= 0),
           actual_request_sha256 TEXT NOT NULL,
           model TEXT NOT NULL,
           path TEXT NOT NULL,
           body_bytes INTEGER NOT NULL CHECK (body_bytes >= 0),
           created_at TEXT NOT NULL,
           UNIQUE(reservation_id, sequence)
         )",
        "INSERT INTO provider_turn_egress_requests_upgrade0045
           (request_id,reservation_id,sequence,actual_request_sha256,model,path,body_bytes,created_at)
         SELECT request_id,reservation_id,sequence,actual_request_sha256,model,path,body_bytes,created_at
         FROM provider_turn_egress_requests",
        "DROP TABLE provider_turn_egress_requests",
        "ALTER TABLE provider_turn_egress_requests_upgrade0045
           RENAME TO provider_turn_egress_requests",
        "CREATE INDEX IF NOT EXISTS provider_turn_egress_reservation_idx
           ON provider_turn_egress_requests(reservation_id, sequence)",
        "CREATE TABLE provider_turn_ledger_requests_upgrade0045 (
           reservation_id TEXT NOT NULL,
           sequence INTEGER NOT NULL CHECK (sequence >= 0),
           ledger_reservation_id TEXT NOT NULL UNIQUE
             REFERENCES inference_reservations(id) ON DELETE RESTRICT,
           created_at_ms INTEGER NOT NULL CHECK (created_at_ms > 0),
           PRIMARY KEY (reservation_id, sequence)
         )",
        "INSERT INTO provider_turn_ledger_requests_upgrade0045
           (reservation_id,sequence,ledger_reservation_id,created_at_ms)
         SELECT reservation_id,sequence,ledger_reservation_id,created_at_ms
         FROM provider_turn_ledger_requests",
        "DROP TABLE provider_turn_ledger_requests",
        "ALTER TABLE provider_turn_ledger_requests_upgrade0045
           RENAME TO provider_turn_ledger_requests",
    ];
    let mut transaction = pool.begin().await.unwrap();
    for statement in statements {
        sqlx::query::query(statement)
            .execute(&mut *transaction)
            .await
            .unwrap();
    }
    transaction.commit().await.unwrap();
}

/// Execute a canonical migration file inside a transaction and roll it back.
/// This simulates a crash during 0045/0046 without a fault-injection framework
/// and without writing `_sqlx_migrations` or changing any migration file.
async fn run_sql_in_rolled_back_transaction(pool: &SqlitePool, sql: &str) {
    let mut transaction = pool.begin().await.unwrap();
    sqlx::raw_sql::raw_sql(sql)
        .execute(&mut *transaction)
        .await
        .unwrap();
    transaction.rollback().await.unwrap();
}

/// Restores the test-only preflight fault seam even if the test panics.
#[cfg(feature = "test-support")]
struct UpgradeFailureGuard;

#[cfg(feature = "test-support")]
impl UpgradeFailureGuard {
    fn armed() -> Self {
        Database::set_test_subscription_upgrade_failure(true);
        Self
    }
}

#[cfg(feature = "test-support")]
impl Drop for UpgradeFailureGuard {
    fn drop(&mut self) {
        Database::set_test_subscription_upgrade_failure(false);
    }
}

#[tokio::test]
async fn migration_0045_upgrades_populated_v44_database() {
    let _guard = TEST_LOCK.lock().await;
    let root = unique_root("populated");
    std::fs::create_dir_all(&root).unwrap();
    let database = build_v44(&root, true).await;

    let db = Database::open(&database).await.unwrap();
    db.close().await;

    let pool = open_pool(&database).await;
    assert_head(&pool).await;
    assert_eq!(fixture_rows(&pool).await, (1, 1, 1));
    assert_payload(&pool).await;
    assert_restored_constraints(&pool).await;
    assert_canonical_schema(&pool, &root).await;
    assert_eq!(preflight_artifacts(&pool).await, 0);
    pool.close().await;

    // A second open must be idempotent: no duplicate migrations or rows.
    let db = Database::open(&database).await.unwrap();
    db.close().await;
    let pool = open_pool(&database).await;
    assert_head(&pool).await;
    assert_eq!(fixture_rows(&pool).await, (1, 1, 1));
    assert_payload(&pool).await;
    assert_zero_cost_bound_accepted(&pool).await;
    pool.close().await;

    let _ = std::fs::remove_dir_all(root);
}

#[tokio::test]
async fn migration_0045_upgrades_v44_without_child_rows() {
    let _guard = TEST_LOCK.lock().await;
    // The child tables exist and are empty, so the preflight still rebuilds
    // them; this covers empty rows, not the absence of child tables.
    let root = unique_root("empty-children");
    std::fs::create_dir_all(&root).unwrap();
    let database = build_v44(&root, false).await;

    let db = Database::open(&database).await.unwrap();
    db.close().await;

    let pool = open_pool(&database).await;
    assert_head(&pool).await;
    assert_eq!(fixture_rows(&pool).await, (1, 0, 0));
    assert_restored_constraints(&pool).await;
    assert_canonical_schema(&pool, &root).await;
    pool.close().await;

    let _ = std::fs::remove_dir_all(root);
}

#[tokio::test]
async fn migration_0045_fresh_install_skips_preflight() {
    let _guard = TEST_LOCK.lock().await;
    // This proves the fresh path is canonical and leaves no artifacts. It does
    // not by itself prove the gate was skipped; the persisted-intermediate,
    // partial-artifact, dirty-history and column-drift tests exercise the gate.
    let root = unique_root("fresh");
    std::fs::create_dir_all(&root).unwrap();
    let database = root.join("fresh.sqlite");

    let db = Database::open(&database).await.unwrap();
    db.close().await;

    let pool = open_pool(&database).await;
    assert_head(&pool).await;
    assert_eq!(preflight_artifacts(&pool).await, 0);
    assert_canonical_schema(&pool, &root).await;
    pool.close().await;

    let _ = std::fs::remove_dir_all(root);
}

#[tokio::test]
async fn migration_0045_converges_from_v45_without_preflight() {
    let _guard = TEST_LOCK.lock().await;
    // Both "preflight skipped" and "preflight ran and 0046 repaired" converge
    // here. The gate's skip behavior is covered by the persisted-intermediate
    // test; this test covers forward-only convergence from v45.
    let root = unique_root("v45");
    std::fs::create_dir_all(&root).unwrap();
    let database = build_schema(&root, 45).await;
    let pool = open_pool(&database).await;
    seed_fixture(&pool, true).await;
    pool.close().await;

    let db = Database::open(&database).await.unwrap();
    db.close().await;

    let pool = open_pool(&database).await;
    assert_head(&pool).await;
    assert_eq!(fixture_rows(&pool).await, (1, 1, 1));
    assert_payload(&pool).await;
    assert_restored_constraints(&pool).await;
    assert_canonical_schema(&pool, &root).await;
    pool.close().await;

    let _ = std::fs::remove_dir_all(root);
}

#[tokio::test]
async fn migration_0045_refuses_unknown_child_table() {
    let _guard = TEST_LOCK.lock().await;
    let root = unique_root("unknown-child");
    std::fs::create_dir_all(&root).unwrap();
    let database = build_v44(&root, true).await;

    let pool = open_pool(&database).await;
    sqlx::query::query(
        "CREATE TABLE mystery_child (
           id TEXT PRIMARY KEY,
           reservation_id TEXT NOT NULL REFERENCES provider_turn_reservations(reservation_id)
         )",
    )
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query::query("INSERT INTO mystery_child(id,reservation_id) VALUES ('m','ptr')")
        .execute(&pool)
        .await
        .unwrap();
    pool.close().await;

    let error = Database::open(&database)
        .await
        .err()
        .expect("an unknown child table must fail closed");
    let factory_native::db::Error::Unavailable(message) = &error else {
        panic!("expected an upgrade error, got {error:?}");
    };
    assert!(message.contains("mystery_child"), "{message}");

    let pool = open_pool(&database).await;
    assert_eq!(max_migration_version(&pool).await, 44);
    assert_eq!(fixture_rows(&pool).await, (1, 1, 1));
    let egress = foreign_keys(&pool, "provider_turn_egress_requests").await;
    assert!(
        egress
            .iter()
            .any(|key| key.2 == "provider_turn_reservations"),
        "the failed preflight must not remove the original foreign key: {egress:?}"
    );
    pool.close().await;

    let _ = std::fs::remove_dir_all(root);
}

#[tokio::test]
async fn migration_0045_resumes_from_persisted_intermediate_state() {
    let _guard = TEST_LOCK.lock().await;
    let root = unique_root("persisted-intermediate");
    std::fs::create_dir_all(&root).unwrap();
    let database = build_v44(&root, true).await;

    let pool = open_pool(&database).await;
    persist_intermediate_preflight(&pool).await;
    assert_eq!(max_migration_version(&pool).await, 44);
    assert_eq!(fixture_rows(&pool).await, (1, 1, 1));
    assert_payload(&pool).await;
    let egress = foreign_keys(&pool, "provider_turn_egress_requests").await;
    assert!(
        !egress
            .iter()
            .any(|key| key.2 == "provider_turn_reservations"),
        "the persisted intermediate state must have weak egress: {egress:?}"
    );
    let ledger = foreign_keys(&pool, "provider_turn_ledger_requests").await;
    assert!(
        !ledger
            .iter()
            .any(|key| key.2 == "provider_turn_reservations"),
        "the persisted intermediate state must have weak ledger: {ledger:?}"
    );
    assert!(
        ledger.iter().any(|key| key.2 == "inference_reservations"),
        "the ledger must keep its inference-reservation reference: {ledger:?}"
    );
    pool.close().await;

    // The Rust gate sees the weak children and skips the rebuild; the
    // canonical migrator applies 0045 and 0046.
    let db = Database::open(&database).await.unwrap();
    db.close().await;

    let pool = open_pool(&database).await;
    assert_head(&pool).await;
    assert_eq!(fixture_rows(&pool).await, (1, 1, 1));
    assert_payload(&pool).await;
    assert_restored_constraints(&pool).await;
    assert_canonical_schema(&pool, &root).await;
    assert_eq!(preflight_artifacts(&pool).await, 0);
    assert!(!table_exists(&pool, "provider_turn_reservations_subscription").await);
    pool.close().await;

    let _ = std::fs::remove_dir_all(root);
}

#[tokio::test]
async fn migration_0045_resumes_from_v45_with_weak_children() {
    let _guard = TEST_LOCK.lock().await;
    let root = unique_root("v45-weak");
    std::fs::create_dir_all(&root).unwrap();
    let database = build_v44(&root, true).await;

    let pool = open_pool(&database).await;
    persist_intermediate_preflight(&pool).await;
    // Apply only the canonical 0045, exactly as the migrator would after the
    // preflight commit. The real version/checksum is recorded, so the next
    // open sees v45 whose two child tables are still weak.
    apply_canonical_migrations(&root, &pool, 45).await;
    assert_eq!(max_migration_version(&pool).await, 45);
    assert_eq!(fixture_rows(&pool).await, (1, 1, 1));
    assert_payload(&pool).await;
    let egress = foreign_keys(&pool, "provider_turn_egress_requests").await;
    assert!(
        !egress
            .iter()
            .any(|key| key.2 == "provider_turn_reservations"),
        "v45 must still expose the weak egress table: {egress:?}"
    );
    let ledger = foreign_keys(&pool, "provider_turn_ledger_requests").await;
    assert!(
        !ledger
            .iter()
            .any(|key| key.2 == "provider_turn_reservations"),
        "v45 must still expose the weak ledger table: {ledger:?}"
    );
    assert!(
        ledger.iter().any(|key| key.2 == "inference_reservations"),
        "the weak ledger must keep its inference-reservation reference: {ledger:?}"
    );
    pool.close().await;

    // The gate sees 0045 already applied and skips the preflight; 0046 is the
    // only remaining migration and restores the canonical child constraints.
    let db = Database::open(&database).await.unwrap();
    db.close().await;

    let pool = open_pool(&database).await;
    assert_head(&pool).await;
    assert_eq!(fixture_rows(&pool).await, (1, 1, 1));
    assert_payload(&pool).await;
    assert_restored_constraints(&pool).await;
    assert_canonical_schema(&pool, &root).await;
    pool.close().await;

    let _ = std::fs::remove_dir_all(root);
}

#[tokio::test]
async fn migration_0045_rolls_back_a_crashed_0045_and_reopens() {
    let _guard = TEST_LOCK.lock().await;
    let root = unique_root("crash-0045");
    std::fs::create_dir_all(&root).unwrap();
    let database = build_v44(&root, true).await;

    let pool = open_pool(&database).await;
    persist_intermediate_preflight(&pool).await;
    let sql = migration_sql("0045_");
    run_sql_in_rolled_back_transaction(&pool, &sql).await;
    assert_eq!(max_migration_version(&pool).await, 44);
    assert_eq!(fixture_rows(&pool).await, (1, 1, 1));
    assert_payload(&pool).await;
    assert!(!table_exists(&pool, "provider_turn_reservations_subscription").await);
    assert_eq!(preflight_artifacts(&pool).await, 0);
    let egress = foreign_keys(&pool, "provider_turn_egress_requests").await;
    assert!(
        !egress
            .iter()
            .any(|key| key.2 == "provider_turn_reservations"),
        "the rolled-back 0045 must leave the weak intermediate state: {egress:?}"
    );
    pool.close().await;

    let db = Database::open(&database).await.unwrap();
    db.close().await;
    let pool = open_pool(&database).await;
    assert_head(&pool).await;
    assert_eq!(fixture_rows(&pool).await, (1, 1, 1));
    assert_payload(&pool).await;
    assert_restored_constraints(&pool).await;
    assert_canonical_schema(&pool, &root).await;
    pool.close().await;

    let _ = std::fs::remove_dir_all(root);
}

#[tokio::test]
async fn migration_0046_rolls_back_a_crashed_0046_and_reopens() {
    let _guard = TEST_LOCK.lock().await;
    let root = unique_root("crash-0046");
    std::fs::create_dir_all(&root).unwrap();
    let database = build_schema(&root, 45).await;
    let pool = open_pool(&database).await;
    seed_fixture(&pool, true).await;
    let sql = migration_sql("0046_");
    run_sql_in_rolled_back_transaction(&pool, &sql).await;
    assert_eq!(max_migration_version(&pool).await, 45);
    assert_eq!(fixture_rows(&pool).await, (1, 1, 1));
    assert_payload(&pool).await;
    assert_restored_constraints(&pool).await;
    pool.close().await;

    let db = Database::open(&database).await.unwrap();
    db.close().await;
    let pool = open_pool(&database).await;
    assert_head(&pool).await;
    assert_eq!(fixture_rows(&pool).await, (1, 1, 1));
    assert_payload(&pool).await;
    assert_restored_constraints(&pool).await;
    assert_canonical_schema(&pool, &root).await;
    pool.close().await;

    let _ = std::fs::remove_dir_all(root);
}

#[tokio::test]
async fn migration_0045_refuses_partial_0045_artifact() {
    let _guard = TEST_LOCK.lock().await;
    let root = unique_root("partial-artifact");
    std::fs::create_dir_all(&root).unwrap();
    let database = build_v44(&root, true).await;

    let pool = open_pool(&database).await;
    sqlx::query::query(
        "CREATE TABLE provider_turn_reservations_subscription (
           reservation_id TEXT PRIMARY KEY
         )",
    )
    .execute(&pool)
    .await
    .unwrap();
    pool.close().await;

    let error = Database::open(&database)
        .await
        .err()
        .expect("a partial 0045 artifact must fail closed");
    let factory_native::db::Error::Unavailable(message) = &error else {
        panic!("expected an upgrade error, got {error:?}");
    };
    assert!(message.contains("partial 0045 artifact"), "{message}");
    assert!(message.contains("database upgrade preflight"), "{message}");

    let pool = open_pool(&database).await;
    assert_eq!(max_migration_version(&pool).await, 44);
    assert_eq!(fixture_rows(&pool).await, (1, 1, 1));
    let egress = foreign_keys(&pool, "provider_turn_egress_requests").await;
    assert!(
        egress
            .iter()
            .any(|key| key.2 == "provider_turn_reservations"),
        "the failed preflight must not remove the original foreign key: {egress:?}"
    );
    pool.close().await;

    let _ = std::fs::remove_dir_all(root);
}

#[tokio::test]
async fn migration_0045_refuses_dirty_migration_history() {
    let _guard = TEST_LOCK.lock().await;
    let root = unique_root("dirty-history");
    std::fs::create_dir_all(&root).unwrap();
    let database = build_v44(&root, true).await;

    let pool = open_pool(&database).await;
    // Test fixture only: a dirty row in a temporary database forces the gate
    // to fail closed. It is not a forged applied migration or checksum.
    sqlx::query::query(
        "INSERT INTO _sqlx_migrations(version,description,success,checksum,execution_time)
         VALUES (9999,'test dirty fixture',0,X'00',0)",
    )
    .execute(&pool)
    .await
    .unwrap();
    pool.close().await;

    let error = Database::open(&database)
        .await
        .err()
        .expect("a dirty migration history must fail closed");
    let factory_native::db::Error::Unavailable(message) = &error else {
        panic!("expected an upgrade error, got {error:?}");
    };
    assert!(message.contains("failed migration 9999"), "{message}");
    assert!(message.contains("database upgrade preflight"), "{message}");

    let pool = open_pool(&database).await;
    assert_eq!(fixture_rows(&pool).await, (1, 1, 1));
    let (dirty,): (i64,) = sqlx::query_as::query_as(
        "SELECT COUNT(*) FROM _sqlx_migrations WHERE version=9999 AND success=0",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(dirty, 1);
    let egress = foreign_keys(&pool, "provider_turn_egress_requests").await;
    assert!(
        egress
            .iter()
            .any(|key| key.2 == "provider_turn_reservations"),
        "the failed preflight must not remove the original foreign key: {egress:?}"
    );
    pool.close().await;

    let _ = std::fs::remove_dir_all(root);
}

#[tokio::test]
async fn migration_0045_refuses_child_column_drift() {
    let _guard = TEST_LOCK.lock().await;
    let root = unique_root("column-drift");
    std::fs::create_dir_all(&root).unwrap();
    let database = build_v44(&root, true).await;

    let pool = open_pool(&database).await;
    sqlx::query::query("ALTER TABLE provider_turn_egress_requests ADD COLUMN unexpected TEXT")
        .execute(&pool)
        .await
        .unwrap();
    pool.close().await;

    let error = Database::open(&database)
        .await
        .err()
        .expect("a child column drift must fail closed");
    let factory_native::db::Error::Unavailable(message) = &error else {
        panic!("expected an upgrade error, got {error:?}");
    };
    assert!(
        message.contains("unexpected column layout for provider_turn_egress_requests"),
        "{message}"
    );

    let pool = open_pool(&database).await;
    assert_eq!(max_migration_version(&pool).await, 44);
    assert_eq!(fixture_rows(&pool).await, (1, 1, 1));
    let egress = foreign_keys(&pool, "provider_turn_egress_requests").await;
    assert!(
        egress
            .iter()
            .any(|key| key.2 == "provider_turn_reservations"),
        "the failed preflight must not remove the original foreign key: {egress:?}"
    );
    pool.close().await;

    let _ = std::fs::remove_dir_all(root);
}

#[tokio::test]
async fn migration_0045_reports_preexisting_foreign_key_violation() {
    let _guard = TEST_LOCK.lock().await;
    let root = unique_root("preexisting-fk");
    std::fs::create_dir_all(&root).unwrap();
    let database = build_v44(&root, true).await;

    // Test fixture only: write an orphan attempt with enforcement disabled on
    // this one disposable connection. The violation predates the preflight and
    // lives outside the two rebuilt child tables, so it must be reported as a
    // database-wide violation instead of being blamed on the rebuild.
    let pool = open_pool(&database).await;
    let mut connection = pool.acquire().await.unwrap();
    sqlx::query::query("PRAGMA foreign_keys=OFF")
        .execute(&mut *connection)
        .await
        .unwrap();
    sqlx::query::query(
        "INSERT INTO attempts(id,run_id,status,created_at)
         VALUES ('orphan-attempt','missing-run','BLOCKED',?1)",
    )
    .bind(NOW)
    .execute(&mut *connection)
    .await
    .unwrap();
    sqlx::query::query("PRAGMA foreign_keys=ON")
        .execute(&mut *connection)
        .await
        .unwrap();
    drop(connection);
    pool.close().await;

    let error = Database::open(&database)
        .await
        .err()
        .expect("a pre-existing foreign key violation must fail closed");
    let factory_native::db::Error::Unavailable(message) = &error else {
        panic!("expected an upgrade error, got {error:?}");
    };
    assert!(
        message.contains("database has 1 foreign key violation(s)"),
        "{message}"
    );
    assert!(message.contains("refusing automatic repair"), "{message}");
    assert!(message.contains("database upgrade preflight"), "{message}");
    assert!(
        !message.contains("preflight left"),
        "the diagnostic must not blame the rebuild for a pre-existing violation: {message}"
    );

    let pool = open_pool(&database).await;
    assert_eq!(max_migration_version(&pool).await, 44);
    assert_eq!(
        fixture_rows(&pool).await,
        (1, 1, 1),
        "the failed preflight must not change the provider-turn rows"
    );
    let (orphan,): (i64,) =
        sqlx::query_as::query_as("SELECT COUNT(*) FROM attempts WHERE id='orphan-attempt'")
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(
        orphan, 1,
        "the failed preflight must not delete the pre-existing orphan row"
    );
    let egress = foreign_keys(&pool, "provider_turn_egress_requests").await;
    assert!(
        egress
            .iter()
            .any(|key| key.2 == "provider_turn_reservations"),
        "the failed preflight must not remove the original foreign key: {egress:?}"
    );
    pool.close().await;

    let _ = std::fs::remove_dir_all(root);
}

#[cfg(feature = "test-support")]
#[tokio::test]
async fn migration_0045_rolls_back_partial_preflight() {
    let _guard = TEST_LOCK.lock().await;
    let root = unique_root("rollback");
    std::fs::create_dir_all(&root).unwrap();
    let database = build_v44(&root, true).await;

    let failure = UpgradeFailureGuard::armed();
    let result = Database::open(&database).await;
    drop(failure);

    let error = result
        .err()
        .expect("an injected preflight failure must abort the open");
    let factory_native::db::Error::Unavailable(message) = &error else {
        panic!("expected an upgrade error, got {error:?}");
    };
    assert!(message.contains("injected"), "{message}");

    let pool = open_pool(&database).await;
    assert_eq!(max_migration_version(&pool).await, 44);
    assert_eq!(fixture_rows(&pool).await, (1, 1, 1));
    let egress = foreign_keys(&pool, "provider_turn_egress_requests").await;
    assert!(
        egress
            .iter()
            .any(|key| key.2 == "provider_turn_reservations"),
        "the rolled-back egress rebuild must keep the original foreign key: {egress:?}"
    );
    assert_eq!(preflight_artifacts(&pool).await, 0);
    pool.close().await;

    // A retry without the fault resumes and completes the upgrade.
    let db = Database::open(&database).await.unwrap();
    db.close().await;
    let pool = open_pool(&database).await;
    assert_head(&pool).await;
    assert_eq!(fixture_rows(&pool).await, (1, 1, 1));
    pool.close().await;

    let _ = std::fs::remove_dir_all(root);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn migration_0045_concurrent_opens_are_bounded_and_recoverable() {
    let _guard = TEST_LOCK.lock().await;
    let root = unique_root("concurrent");
    std::fs::create_dir_all(&root).unwrap();
    let database = build_v44(&root, true).await;

    let first = tokio::spawn({
        let database = database.clone();
        async move { Database::open(&database).await }
    });
    let second = tokio::spawn({
        let database = database.clone();
        async move { Database::open(&database).await }
    });
    let first = first.await.unwrap();
    let second = second.await.unwrap();
    let concurrent_successes = i32::from(first.is_ok()) + i32::from(second.is_ok());
    if let Ok(db) = first {
        db.close().await;
    }
    if let Ok(db) = second {
        db.close().await;
    }

    // This is a bounded observation, not a universal guarantee: the
    // SQLx-SQLite migrator has no cross-process lock, so one concurrent open
    // may fail closed with a busy/conflict error. The invariant is no
    // corruption and sequential recovery, not 2/2 success in every run.
    let db = Database::open(&database).await.unwrap();
    db.close().await;

    let pool = open_pool(&database).await;
    assert_head(&pool).await;
    assert_eq!(fixture_rows(&pool).await, (1, 1, 1));
    assert_payload(&pool).await;
    assert_restored_constraints(&pool).await;
    eprintln!("concurrent opens that succeeded: {concurrent_successes}/2");
    pool.close().await;

    let _ = std::fs::remove_dir_all(root);
}
