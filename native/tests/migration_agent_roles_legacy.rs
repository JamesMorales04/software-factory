//! Upgrade evidence for migration 0091.
//!
//! A database that applied the 0090 probe-integrity schema can still carry
//! capability verification from the pre-probe candidate. Opening it through
//! 0091 must clear every `verified_*` flag that is not backed by an
//! `applied=1` probe with matching `capability-probe:<id>` evidence.

use std::path::{Path, PathBuf};

use sqlx::Row;
use sqlx_sqlite::{SqliteConnectOptions, SqlitePoolOptions};

async fn apply_through(root: &Path, maximum: u64) -> (PathBuf, sqlx_sqlite::SqlitePool) {
    let migrations = root.join("migrations");
    std::fs::create_dir_all(&migrations).unwrap();
    let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("../migrations");
    for entry in std::fs::read_dir(source).unwrap() {
        let entry = entry.unwrap();
        let name = entry.file_name();
        let name = name.to_string_lossy();
        let version = name
            .split('_')
            .next()
            .and_then(|value| value.parse::<u64>().ok())
            .unwrap_or_default();
        if version > 0 && version <= maximum && name.ends_with(".sql") {
            std::fs::copy(entry.path(), migrations.join(name.as_ref())).unwrap();
        }
    }
    let database = root.join("factory.sqlite");
    let pool = SqlitePoolOptions::new()
        .max_connections(1)
        .connect_with(
            SqliteConnectOptions::new()
                .filename(&database)
                .create_if_missing(true)
                .foreign_keys(true),
        )
        .await
        .unwrap();
    sqlx::migrate::Migrator::new(migrations.as_path())
        .await
        .unwrap()
        .run(&pool)
        .await
        .unwrap();
    (migrations, pool)
}

#[tokio::test]
async fn migration_0091_clears_legacy_verification_without_applied_probe() {
    let root = std::env::temp_dir().join(format!(
        "factory-agent-roles-migration-0091-{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&root);
    let (migrations, pool) = apply_through(&root, 90).await;
    sqlx::query::query(
        "UPDATE agent_model_capabilities
         SET verified_supports_structured_output=1,
             verified_supports_tool_calls=1,
             verified_at='2026-11-25T00:00:00Z',
             verification_source='LEGACY',
             evidence_ref='legacy:probe',
             verification_applied_at='2026-11-25T00:00:00Z'
         WHERE provider='opencode-go' AND model='deepseek-v4.1-flash'",
    )
    .execute(&pool)
    .await
    .unwrap();

    let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("../migrations");
    std::fs::copy(
        source.join("0091_agent_capability_probe_authorization_guards.sql"),
        migrations.join("0091_agent_capability_probe_authorization_guards.sql"),
    )
    .unwrap();
    sqlx::migrate::Migrator::new(migrations.as_path())
        .await
        .unwrap()
        .run(&pool)
        .await
        .unwrap();

    let row = sqlx::query::query(
        "SELECT verified_supports_structured_output,verified_supports_tool_calls,
                verified_at,verification_source,evidence_ref,verification_applied_at
         FROM agent_model_capabilities
         WHERE provider='opencode-go' AND model='deepseek-v4.1-flash'",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(
        row.try_get::<i64, _>("verified_supports_structured_output")
            .unwrap(),
        0
    );
    assert_eq!(
        row.try_get::<i64, _>("verified_supports_tool_calls")
            .unwrap(),
        0
    );
    assert_eq!(row.try_get::<String, _>("verified_at").unwrap(), "");
    assert_eq!(row.try_get::<String, _>("verification_source").unwrap(), "");
    assert_eq!(row.try_get::<String, _>("evidence_ref").unwrap(), "");
    assert_eq!(
        row.try_get::<String, _>("verification_applied_at").unwrap(),
        ""
    );

    let trigger: String = sqlx::query::query(
        "SELECT name FROM sqlite_master
         WHERE type='trigger'
           AND name='agent_capability_probe_authorizations_immutable_delete'",
    )
    .fetch_one(&pool)
    .await
    .unwrap()
    .try_get("name")
    .unwrap();
    assert_eq!(
        trigger,
        "agent_capability_probe_authorizations_immutable_delete"
    );
    pool.close().await;
    let _ = std::fs::remove_dir_all(root);
}
