//! Migration evidence for 0101: durable S4 repair packets and frozen writer
//! commands. The tables are internal-only and add no Office or Core surface.

use std::path::{Path, PathBuf};

use sqlx_sqlite::{SqliteConnectOptions, SqlitePoolOptions};

async fn apply_all(root: &Path) -> (PathBuf, sqlx_sqlite::SqlitePool) {
    let migrations = root.join("migrations");
    std::fs::create_dir_all(&migrations).unwrap();
    let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("../migrations");
    for entry in std::fs::read_dir(source).unwrap() {
        let entry = entry.unwrap();
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if name.ends_with(".sql") {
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
async fn migration_0101_creates_s4_writer_scope_tables_and_immutability() {
    let root = std::env::temp_dir().join(format!(
        "factory-agent-roles-s4-migration-{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&root);
    let (_migrations, pool) = apply_all(&root).await;

    let applied: i64 = sqlx::query_scalar::query_scalar(
        "SELECT COUNT(*) FROM _sqlx_migrations WHERE version=101 AND success=1",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(applied, 1);

    for table in ["agent_repair_packets", "agent_frozen_commands"] {
        let count: i64 = sqlx::query_scalar::query_scalar(
            "SELECT COUNT(*) FROM sqlite_master WHERE type='table' AND name=?1",
        )
        .bind(table)
        .fetch_one(&pool)
        .await
        .unwrap();
        assert_eq!(count, 1, "{table}");
    }
    for trigger in [
        "agent_repair_packets_immutable_identity",
        "agent_repair_packets_immutable_delete",
        "agent_frozen_commands_immutable_update",
        "agent_frozen_commands_immutable_delete",
    ] {
        let count: i64 = sqlx::query_scalar::query_scalar(
            "SELECT COUNT(*) FROM sqlite_master WHERE type='trigger' AND name=?1",
        )
        .bind(trigger)
        .fetch_one(&pool)
        .await
        .unwrap();
        assert_eq!(count, 1, "{trigger}");
    }
    let bound_index: i64 = sqlx::query_scalar::query_scalar(
        "SELECT COUNT(*) FROM sqlite_master
         WHERE type='index' AND name='agent_repair_packets_handoff_idx'",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(bound_index, 1);

    for role in ["implementer", "repairer"] {
        let structured: i64 = sqlx::query_scalar::query_scalar(
            "SELECT requires_structured_output FROM agent_role_definitions WHERE role=?1",
        )
        .bind(role)
        .fetch_one(&pool)
        .await
        .unwrap();
        assert_eq!(structured, 1, "{role}");
    }

    let columns: i64 = sqlx::query_scalar::query_scalar(
        "SELECT COUNT(*) FROM pragma_table_info('agent_repair_packets')
         WHERE name IN (
           'parent_candidate_sha','allowed_commands_json','expires_at',
           'result_candidate_id','result_candidate_sha','closed_at','closed_by'
         )",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(columns, 7);

    let _ = std::fs::remove_dir_all(root);
}
