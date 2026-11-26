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

    for table in [
        "agent_repair_packets",
        "agent_frozen_commands",
        "agent_attempt_work_units",
    ] {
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
        "agent_attempt_work_units_immutable_update",
        "agent_attempt_work_units_immutable_delete",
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

    // Functional CHECK/unique/immutability evidence for 0101.
    let now = "2026-11-26T00:00:00Z";
    for statement in [
        "INSERT INTO projects(id,repository,base_commit,created_at,identity)
         VALUES ('project-x','/repo','aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa',?1,'identity-x')",
        "INSERT INTO actions(id,project_id,objective,provider,model,risk,status,objective_sha256,created_at)
         VALUES ('action-x','project-x','objective','p','m','R1','AUTHORIZED',?2,?1)",
        "INSERT INTO campaigns(id,action_id,status,created_at)
         VALUES ('campaign-x','action-x','AUTHORIZED',?1)",
        "INSERT INTO runs(id,campaign_id,status,created_at)
         VALUES ('run-x','campaign-x','RUNNING',?1)",
        "INSERT INTO attempts(id,run_id,status,created_at,sandbox_ready)
         VALUES ('attempt-x','run-x','COMPLETED',?1,1)",
        "INSERT INTO attempts(id,run_id,status,created_at,sandbox_ready)
         VALUES ('attempt-y','run-x','COMPLETED',?1,1)",
        "INSERT INTO candidates(id,attempt_id,action_spec_sha256,commit_sha,tree_sha,implementer_id,created_at,integration,lineage_json)
         VALUES ('cand-x','attempt-x',?2,'aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa',
                 'bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb','impl',?1,0,'[]')",
        "INSERT INTO candidates(id,attempt_id,action_spec_sha256,commit_sha,tree_sha,implementer_id,created_at,integration,lineage_json)
         VALUES ('cand-y','attempt-y',?2,'cccccccccccccccccccccccccccccccccccccccc',
                 'dddddddddddddddddddddddddddddddddddddddd','impl',?1,0,'[]')",
    ] {
        sqlx::query::query(statement)
            .bind(now)
            .bind("a".repeat(64))
            .execute(&pool)
            .await
            .unwrap();
    }
    let packet_sql = "INSERT INTO agent_repair_packets
      (packet_id,campaign_id,operation_id,work_unit_id,rejected_candidate_id,
       rejected_candidate_sha,parent_candidate_sha,candidate_ordinal,next_candidate_ordinal,
       risk,assurance,allowed_paths_json,forbidden_paths_json,allowed_commands_json,
       rejected_evidence_refs_json,failed_check_refs_json,finding_refs_json,state,
       handoff_id,expires_at,result_candidate_id,result_candidate_sha,created_by,created_at,
       bound_at,closed_at,closed_by,updated_at)
      VALUES (?1,'campaign-x','operation-x','unit-x',?2,?3,NULL,?4,?5,'R1','STANDARD',
              '[]','[]','[]','[]','[]','[]',?6,NULL,NULL,NULL,NULL,'core',?7,NULL,NULL,NULL,?7)";
    sqlx::query::query(packet_sql)
        .bind("packet-ok")
        .bind("cand-x")
        .bind("a".repeat(40))
        .bind(1_i64)
        .bind(2_i64)
        .bind("OPEN")
        .bind(now)
        .execute(&pool)
        .await
        .unwrap();
    assert!(
        sqlx::query::query(packet_sql)
            .bind("packet-duplicate")
            .bind("cand-x")
            .bind("a".repeat(40))
            .bind(1_i64)
            .bind(2_i64)
            .bind("OPEN")
            .bind(now)
            .execute(&pool)
            .await
            .is_err()
    );
    assert!(
        sqlx::query::query(
            "UPDATE agent_repair_packets SET work_unit_id='widened' WHERE packet_id='packet-ok'"
        )
        .execute(&pool)
        .await
        .is_err()
    );
    assert!(
        sqlx::query::query(packet_sql)
            .bind("packet-bad-ordinal")
            .bind("cand-y")
            .bind("c".repeat(40))
            .bind(1_i64)
            .bind(1_i64)
            .bind("OPEN")
            .bind(now)
            .execute(&pool)
            .await
            .is_err()
    );
    assert!(
        sqlx::query::query(
            "UPDATE agent_repair_packets SET state='CONSUMED' WHERE packet_id='packet-ok'"
        )
        .execute(&pool)
        .await
        .is_err()
    );

    let _ = std::fs::remove_dir_all(root);
}
