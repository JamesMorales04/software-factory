//! Upgrade evidence for migrations 0091, 0092 and 0093.
//!
//! A database that applied the 0090 probe-integrity schema can still carry
//! capability verification from the pre-probe candidate. 0091 clears every
//! `verified_*` flag that is not backed by an `applied=1` probe with matching
//! `capability-probe:<id>` evidence. 0092 preserves the applied-probe
//! watermark, including a FAILED probe. 0093 requires the probe's
//! `completed_at` to equal `verification_applied_at`, so a matching evidence
//! reference with a different timestamp cannot keep stale verification.

use std::path::{Path, PathBuf};

use factory_native::db::Database;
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
async fn migration_0103_seeds_scheduler_policy_and_creates_core_wiring_tables() {
    let root = std::env::temp_dir().join(format!(
        "factory-agent-runtime-migration-0103-{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).unwrap();
    let path = root.join("factory.sqlite");
    let db = Database::open(&path).await.unwrap();
    let policy = db.agent_scheduler_policy().await.unwrap();
    assert_eq!(policy.revision, 1);
    assert_eq!(policy.source, "SEEDED_DEFAULT");
    assert_eq!(policy.max_open_handoffs, 32);
    assert_eq!(policy.max_handoff_depth, 8);
    assert_eq!(policy.max_handoff_bytes, 262_144);
    assert_eq!(policy.handoff_ttl_seconds, 900);
    assert_eq!(policy.non_streaming_model_guard, "TRANSPORT_ALIVE");
    assert_eq!(policy.source_manifest.len(), 10);
    assert_eq!(policy.actor, "core-migration");
    assert!(matches!(
        db.agent_campaign_facts("missing").await,
        Err(factory_native::db::Error::NotFound)
    ));
    assert!(matches!(
        db.agent_campaign_spec("missing").await,
        Err(factory_native::db::Error::NotFound)
    ));
    assert!(db.agent_runtime_events("missing").await.unwrap().is_empty());
    assert!(matches!(
        db.agent_campaign_runtime_state("missing").await,
        Err(factory_native::db::Error::NotFound)
    ));
    let pool = SqlitePoolOptions::new()
        .max_connections(1)
        .connect_with(
            SqliteConnectOptions::new()
                .filename(&path)
                .foreign_keys(true),
        )
        .await
        .unwrap();
    let columns: Vec<(String,)> =
        sqlx::query_as::query_as("SELECT name FROM pragma_table_info('agent_campaign_facts')")
            .fetch_all(&pool)
            .await
            .unwrap();
    let columns = columns.into_iter().map(|(name,)| name).collect::<Vec<_>>();
    for expected in [
        "project_id",
        "operation_id",
        "route_revisions_json",
        "definition_revisions_json",
        "runtime_policy_revision",
        "supervisor_policy_revision",
        "prepared_at",
    ] {
        assert!(columns.iter().any(|name| name == expected), "{expected}");
    }
    let project_columns: Vec<(String,)> =
        sqlx::query_as::query_as("SELECT name FROM pragma_table_info('project_configs')")
            .fetch_all(&pool)
            .await
            .unwrap();
    assert!(
        project_columns
            .into_iter()
            .any(|(name,)| name == "forbidden_paths_json")
    );
    let triggers: Vec<(String,)> =
        sqlx::query_as::query_as("SELECT name FROM sqlite_master WHERE type='trigger'")
            .fetch_all(&pool)
            .await
            .unwrap();
    let triggers = triggers.into_iter().map(|(name,)| name).collect::<Vec<_>>();
    for expected in [
        "agent_scheduler_policy_revisions_immutable_update",
        "agent_scheduler_policy_revisions_immutable_delete",
        "agent_supervision_events_immutable_update",
        "agent_supervision_events_immutable_delete",
        "agent_campaign_specs_immutable_update",
        "agent_campaign_specs_immutable_delete",
        "agent_runtime_events_immutable_update",
        "agent_runtime_events_immutable_delete",
    ] {
        assert!(triggers.iter().any(|name| name == expected), "{expected}");
    }
    assert!(
        sqlx::query::query(
            "UPDATE agent_scheduler_policy_revisions SET max_open_handoffs=1 WHERE revision=1"
        )
        .execute(&pool)
        .await
        .is_err()
    );
    assert!(
        sqlx::query::query("DELETE FROM agent_scheduler_policy_revisions WHERE revision=1")
            .execute(&pool)
            .await
            .is_err()
    );
    assert!(
        sqlx::query::query(
            "INSERT INTO agent_scheduler_policy_revisions
             (revision,source,schema_version,max_open_handoffs,max_handoff_depth,
              max_handoff_bytes,handoff_ttl_seconds,lease_ttl_seconds,
              lease_renewal_grace_seconds,session_idle_timeout_seconds,
              streaming_model_guard_seconds,non_streaming_model_guard,cancel_grace_seconds,
              source_manifest_json,actor,reason,created_at)
             VALUES (2,'EXPLICIT',1,0,8,262144,900,900,60,300,300,'TRANSPORT_ALIVE',10,
                     '{}','test','invalid','2026-11-25T00:00:00Z')"
        )
        .execute(&pool)
        .await
        .is_err()
    );
    sqlx::query::query(
        "INSERT INTO agent_handoffs
         (handoff_id,schema,campaign_id,operation_id,correlation_id,idempotency_key,
          request_digest,from_role,from_session_id,from_principal_id,to_role,task,
          expected_schema,risk,assurance,state,envelope_json,revision,expires_at,
          created_at,updated_at)
         VALUES ('event-handoff','factory.handoff.v1','campaign','operation',
                 'correlation','key',?1,'lead','session-lead','principal-lead','triage',
                 'triage','factory.triage_decision.v1','R1','STANDARD','VALIDATED','{}',1,
                 '2026-11-25T00:15:00Z','2026-11-25T00:00:00Z',
                 '2026-11-25T00:00:00Z')",
    )
    .bind("a".repeat(64))
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query::query(
        "INSERT INTO agent_supervision_events
         (handoff_id,campaign_id,operation_id,supervisor_session_id,trigger,created_at)
         VALUES ('event-handoff','campaign','operation','session','STAGE_TRANSITION',
                 '2026-11-25T00:00:00Z')",
    )
    .execute(&pool)
    .await
    .unwrap();
    assert!(
        sqlx::query::query(
            "UPDATE agent_supervision_events SET trigger='NO_PROGRESS'
             WHERE handoff_id='event-handoff'"
        )
        .execute(&pool)
        .await
        .is_err()
    );
    assert!(
        sqlx::query::query("DELETE FROM agent_supervision_events WHERE handoff_id='event-handoff'")
            .execute(&pool)
            .await
            .is_err()
    );
    pool.close().await;
    db.close().await;
    let _ = std::fs::remove_dir_all(root);
}

#[tokio::test]
async fn migrations_0091_0092_0093_clear_legacy_verification_and_preserve_failed_watermark() {
    let root = std::env::temp_dir().join(format!(
        "factory-agent-roles-migration-0092-{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&root);
    let (migrations, pool) = apply_through(&root, 90).await;
    sqlx::query::query(
        "INSERT INTO provider_settings
         (provider,kind,model,base_url,auth_mode,credential_ciphertext,credential_nonce,
          credential_fingerprint,enabled,is_default,max_turns,max_input_tokens,
          max_output_tokens,max_cost_micros,input_micros_per_million,
          output_micros_per_million,revision,updated_at)
         VALUES ('opencode-go','opencode','deepseek-v4.1-flash','https://provider.example/v1',
                 'api_key','ciphertext','nonce','fingerprint',1,1,4,100000,32768,
                 500000,1000,2000,1,'2026-11-25T00:00:00Z')",
    )
    .execute(&pool)
    .await
    .unwrap();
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
    sqlx::query::query(
        "INSERT INTO agent_capability_probes
         (probe_id,provider,model,authorization_id,request_digest,status,
          structured_output_passed,tool_calls_passed,calls,input_tokens,
          output_tokens,cost_micros,usage_known,response_digest,detail,actor,
          applied,started_at,completed_at)
         VALUES ('failed-applied','opencode-go','deepseek-v4.1-flash','auth-failed',?1,'FAILED',
                 0,0,2,20,10,9,1,?2,'structured=FAILED;tools=FAILED','owner',1,
                 '2026-11-25T00:00:04Z','2026-11-25T00:00:05Z')",
    )
    .bind("a".repeat(64))
    .bind("b".repeat(64))
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query::query(
        "INSERT INTO agent_capability_probes
         (probe_id,provider,model,authorization_id,request_digest,status,
          structured_output_passed,tool_calls_passed,calls,input_tokens,
          output_tokens,cost_micros,usage_known,response_digest,detail,actor,
          applied,started_at,completed_at)
         VALUES ('old-backlog','opencode-go','deepseek-v4.1-flash','auth-old',?1,'PASSED',
                 1,1,2,20,10,9,1,?2,'structured=PASSED;tools=PASSED','owner',0,
                 '2026-11-25T00:00:03Z','2026-11-25T00:00:04Z')",
    )
    .bind("c".repeat(64))
    .bind("d".repeat(64))
    .execute(&pool)
    .await
    .unwrap();

    sqlx::query::query(
        "INSERT INTO agent_model_capabilities
         (provider,model,declared_supports_structured_output,declared_supports_tool_calls,
          declared_max_context_tokens,declared_max_output_tokens,declaration_source,
          verified_supports_structured_output,verified_supports_tool_calls,
          verified_at,verification_source,evidence_ref,verification_applied_at,updated_at)
         VALUES ('fixture','valid',1,1,128000,32768,'LEGACY',1,1,
                 '2026-11-25T00:00:07Z','CORE_CAPABILITY_PROBE',
                 'capability-probe:valid-probe','2026-11-25T00:00:07Z','2026-11-25T00:00:07Z')",
    )
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query::query(
        "INSERT INTO agent_model_capabilities
         (provider,model,declared_supports_structured_output,declared_supports_tool_calls,
          declared_max_context_tokens,declared_max_output_tokens,declaration_source,
          verified_supports_structured_output,verified_supports_tool_calls,
          verified_at,verification_source,evidence_ref,verification_applied_at,updated_at)
         VALUES ('fixture','mismatch',1,1,128000,32768,'LEGACY',1,1,
                 '2026-11-25T00:00:08Z','CORE_CAPABILITY_PROBE',
                 'capability-probe:mismatch-probe','2026-11-25T00:00:08Z','2026-11-25T00:00:08Z')",
    )
    .execute(&pool)
    .await
    .unwrap();
    for (probe, model, completed) in [
        ("valid-probe", "valid", "2026-11-25T00:00:07Z"),
        ("mismatch-probe", "mismatch", "2026-11-25T00:00:09Z"),
    ] {
        sqlx::query::query(
            "INSERT INTO agent_capability_probes
             (probe_id,provider,model,authorization_id,request_digest,status,
              structured_output_passed,tool_calls_passed,calls,input_tokens,
              output_tokens,cost_micros,usage_known,response_digest,detail,actor,
              applied,started_at,completed_at)
             VALUES (?1,'fixture',?2,'auth-fixture',?3,'PASSED',1,1,2,20,10,9,1,?4,
                     'structured=PASSED;tools=PASSED','owner',1,
                     '2026-11-25T00:00:06Z',?5)",
        )
        .bind(probe)
        .bind(model)
        .bind("a".repeat(64))
        .bind("b".repeat(64))
        .bind(completed)
        .execute(&pool)
        .await
        .unwrap();
    }

    let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("../migrations");
    for migration in [
        "0091_agent_capability_probe_authorization_guards.sql",
        "0092_agent_capability_probe_watermark.sql",
        "0093_agent_capability_probe_watermark_timestamp.sql",
    ] {
        std::fs::copy(source.join(migration), migrations.join(migration)).unwrap();
    }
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
        "2026-11-25T00:00:05Z"
    );

    let valid = sqlx::query::query(
        "SELECT verified_supports_structured_output,verified_supports_tool_calls,
                evidence_ref,verification_applied_at
         FROM agent_model_capabilities WHERE provider='fixture' AND model='valid'",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(
        valid
            .try_get::<i64, _>("verified_supports_structured_output")
            .unwrap(),
        1
    );
    assert_eq!(
        valid
            .try_get::<i64, _>("verified_supports_tool_calls")
            .unwrap(),
        1
    );
    assert_eq!(
        valid.try_get::<String, _>("evidence_ref").unwrap(),
        "capability-probe:valid-probe"
    );
    assert_eq!(
        valid
            .try_get::<String, _>("verification_applied_at")
            .unwrap(),
        "2026-11-25T00:00:07Z"
    );

    let mismatch = sqlx::query::query(
        "SELECT verified_supports_structured_output,verified_supports_tool_calls,
                evidence_ref,verification_applied_at
         FROM agent_model_capabilities WHERE provider='fixture' AND model='mismatch'",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(
        mismatch
            .try_get::<i64, _>("verified_supports_structured_output")
            .unwrap(),
        0
    );
    assert_eq!(
        mismatch
            .try_get::<i64, _>("verified_supports_tool_calls")
            .unwrap(),
        0
    );
    assert_eq!(mismatch.try_get::<String, _>("evidence_ref").unwrap(), "");
    assert_eq!(
        mismatch
            .try_get::<String, _>("verification_applied_at")
            .unwrap(),
        "2026-11-25T00:00:09Z"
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

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(
            root.join("factory.sqlite"),
            std::fs::Permissions::from_mode(0o600),
        )
        .unwrap();
    }
    let db = Database::open(&root.join("factory.sqlite")).await.unwrap();
    let capability = db
        .agent_model_capabilities()
        .await
        .unwrap()
        .into_iter()
        .find(|entry| entry.provider == "opencode-go" && entry.model == "deepseek-v4.1-flash")
        .unwrap();
    assert_eq!(
        capability.verification_state,
        factory_native::agent_roles::AgentCapabilityVerificationState::Failed
    );
    assert!(!capability.verified_supports_structured_output);
    assert!(!capability.verified_supports_tool_calls);
    db.close().await;
    let _ = std::fs::remove_dir_all(root);
}

#[tokio::test]
async fn migrations_0094_0095_create_the_runtime_ledger_and_keep_model_call_rows() {
    let root = std::env::temp_dir().join(format!(
        "factory-agent-roles-migration-0095-{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&root);
    let (migrations, pool) = apply_through(&root, 93).await;
    sqlx::query::query(
        "INSERT INTO model_call_reservations
         (reservation_id,role,principal_id,project_id,objective_id,scope_id,provider,model,
          purpose,request_sha256,max_input_tokens,max_output_tokens,max_total_tokens,
          max_cost_micros,input_tokens,output_tokens,total_tokens,cost_micros,usage_known,
          response_text,state,error,expires_at_ms,created_at,updated_at)
         VALUES ('legacy-reservation','LEAD','principal','project','objective','scope',
                 'provider','model','purpose',?1,1000,1000,2000,3000,10,5,15,7,1,
                 NULL,'SETTLED',NULL,9999999999999,
                 '2026-11-25T00:00:00Z','2026-11-25T00:00:00Z')",
    )
    .bind("a".repeat(64))
    .execute(&pool)
    .await
    .unwrap();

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
        if version > 93 && name.ends_with(".sql") {
            std::fs::copy(entry.path(), migrations.join(name.as_ref())).unwrap();
        }
    }
    sqlx::migrate::Migrator::new(migrations.as_path())
        .await
        .unwrap()
        .run(&pool)
        .await
        .unwrap();

    let indexes: Vec<(String,)> = sqlx::query_as::query_as(
        "SELECT name FROM pragma_index_list('model_call_reservations') ORDER BY name",
    )
    .fetch_all(&pool)
    .await
    .unwrap();
    let names: Vec<String> = indexes.into_iter().map(|(name,)| name).collect();
    for expected in [
        "model_call_settled_identity_idx",
        "model_call_unresolved_identity_idx",
        "model_call_scope_idx",
        "model_call_objective_idx",
        "model_call_ledger_reservation_idx",
    ] {
        assert!(
            names.iter().any(|name| name == expected),
            "missing index {expected}: {names:?}"
        );
    }

    let kept: (String, i64) = sqlx::query_as::query_as(
        "SELECT role,cost_micros FROM model_call_reservations WHERE reservation_id='legacy-reservation'",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(kept, ("LEAD".into(), 7));
    sqlx::query::query(
        "INSERT INTO model_call_reservations
         (reservation_id,role,principal_id,project_id,objective_id,scope_id,provider,model,
          purpose,request_sha256,max_input_tokens,max_output_tokens,max_total_tokens,
          max_cost_micros,usage_known,state,expires_at_ms,created_at,updated_at)
         VALUES ('agent-reservation','AGENT','principal','project','campaign','handoff',
                 'provider','model','agent:planner','?1',1000,1000,2000,3000,0,'RESERVED',
                 9999999999999,'2026-11-25T00:00:00Z','2026-11-25T00:00:00Z')",
    )
    .bind("b".repeat(64))
    .execute(&pool)
    .await
    .unwrap();

    let handoff_columns: i64 = sqlx::query_scalar::query_scalar(
        "SELECT COUNT(*) FROM pragma_table_info('agent_handoffs')
         WHERE name IN ('operation_id','parent_handoff_id','from_session_id','from_principal_id',
                        'to_session_id','envelope_json','revision')",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(handoff_columns, 7);
    let lease_generation: i64 = sqlx::query_scalar::query_scalar(
        "SELECT COUNT(*) FROM pragma_table_info('agent_handoffs') WHERE name='lease_generation'",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(lease_generation, 1);
    let policy_revision: i64 = sqlx::query_scalar::query_scalar(
        "SELECT COUNT(*) FROM pragma_table_info('intervention_proposals')
         WHERE name='policy_revision'",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(policy_revision, 1);
    let final_decision_index: i64 = sqlx::query_scalar::query_scalar(
        "SELECT COUNT(*) FROM sqlite_master WHERE type='index'
         AND name='supervision_decisions_one_final_per_proposal_idx'",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(final_decision_index, 1);
    let role_packs: i64 = sqlx::query_scalar::query_scalar(
        "SELECT COUNT(*) FROM pragma_table_info('agent_campaign_facts')
         WHERE name='tool_pack_revisions_json'",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(role_packs, 1);
    let frozen_graphs: i64 = sqlx::query_scalar::query_scalar(
        "SELECT COUNT(*) FROM sqlite_master WHERE type='table' AND name='agent_frozen_work_graphs'",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(frozen_graphs, 1);
    for table in ["agent_routing_facts", "agent_supervision_events"] {
        let exists: i64 = sqlx::query_scalar::query_scalar(
            "SELECT COUNT(*) FROM sqlite_master WHERE type='table' AND name=?1",
        )
        .bind(table)
        .fetch_one(&pool)
        .await
        .unwrap();
        assert_eq!(exists, 1, "{table}");
    }
    let receipts: i64 = sqlx::query_scalar::query_scalar(
        "SELECT COUNT(*) FROM sqlite_master WHERE type='table' AND name='handoff_receipts'",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(receipts, 1);
    let _ = std::fs::remove_dir_all(root);
}

#[tokio::test]
async fn migration_0100_marks_only_the_two_discovery_roles_and_keeps_immutability() {
    let root = std::env::temp_dir().join(format!(
        "factory-agent-discovery-migration-0100-{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&root);
    let (_migrations, pool) = apply_through(&root, 100).await;

    let rows = sqlx::query::query(
        "SELECT role, requires_structured_output
         FROM agent_role_definitions ORDER BY role",
    )
    .fetch_all(&pool)
    .await
    .unwrap();
    let mut flags = std::collections::BTreeMap::new();
    for row in rows {
        flags.insert(
            row.try_get::<String, _>("role").unwrap(),
            row.try_get::<i64, _>("requires_structured_output").unwrap(),
        );
    }
    assert_eq!(flags.len(), 16);
    for role in ["explorer", "librarian"] {
        assert_eq!(flags.get(role), Some(&1), "{role} must be structured");
    }
    for role in ["implementer", "repairer"] {
        assert_eq!(flags.get(role), Some(&0), "{role} must stay unchanged");
    }
    assert_eq!(flags.values().filter(|value| **value == 1).count(), 14);

    let update = sqlx::query::query(
        "UPDATE agent_role_definitions SET display_name='changed' WHERE role='explorer'",
    )
    .execute(&pool)
    .await;
    assert!(update.is_err(), "the definition update trigger must remain");
    let delete = sqlx::query::query("DELETE FROM agent_role_definitions WHERE role='explorer'")
        .execute(&pool)
        .await;
    assert!(delete.is_err(), "the definition delete trigger must remain");
    let exists: i64 = sqlx::query_scalar::query_scalar(
        "SELECT COUNT(*) FROM agent_role_definitions
         WHERE role='explorer' AND display_name='Explorer'",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(exists, 1);
    let _ = std::fs::remove_dir_all(root);
}

#[tokio::test]
async fn migration_0105_creates_the_frozen_work_unit_bridge_and_immutability() {
    let root = std::env::temp_dir().join(format!(
        "factory-agent-workgraph-migration-0105-{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).unwrap();
    let path = root.join("factory.sqlite");
    let db = Database::open(&path).await.unwrap();
    let pool = SqlitePoolOptions::new()
        .max_connections(1)
        .connect_with(
            SqliteConnectOptions::new()
                .filename(&path)
                .foreign_keys(true),
        )
        .await
        .unwrap();
    let columns: Vec<(String,)> =
        sqlx::query_as::query_as("SELECT name FROM pragma_table_info('agent_campaign_work_units')")
            .fetch_all(&pool)
            .await
            .unwrap();
    let columns = columns.into_iter().map(|(name,)| name).collect::<Vec<_>>();
    for expected in [
        "campaign_id",
        "graph_revision",
        "unit_id",
        "status",
        "spec_sha256",
        "unit_spec_json",
        "unit_spec_sha256",
        "paths_json",
        "depends_on_json",
        "run_id",
        "attempt_id",
    ] {
        assert!(columns.iter().any(|name| name == expected), "{expected}");
    }
    let triggers: Vec<(String,)> =
        sqlx::query_as::query_as("SELECT name FROM sqlite_master WHERE type='trigger'")
            .fetch_all(&pool)
            .await
            .unwrap();
    let triggers = triggers.into_iter().map(|(name,)| name).collect::<Vec<_>>();
    assert!(
        triggers
            .iter()
            .any(|name| name == "agent_campaign_work_units_identity_immutable")
    );
    assert!(
        triggers
            .iter()
            .any(|name| name == "agent_campaign_work_units_immutable_delete")
    );
    let foreign_keys: Vec<(String, String)> = sqlx::query_as::query_as(
        "SELECT \"table\",\"from\" FROM pragma_foreign_key_list('agent_campaign_work_units')",
    )
    .fetch_all(&pool)
    .await
    .unwrap();
    for table in ["runs", "attempts", "candidates"] {
        assert!(
            foreign_keys.iter().any(|(target, _)| target == table),
            "{table}"
        );
    }
    let indexes: Vec<(String,)> =
        sqlx::query_as::query_as("SELECT name FROM sqlite_master WHERE type='index'")
            .fetch_all(&pool)
            .await
            .unwrap();
    let indexes = indexes.into_iter().map(|(name,)| name).collect::<Vec<_>>();
    for expected in [
        "supervision_findings_handoff_unique",
        "intervention_proposals_handoff_unique",
    ] {
        assert!(indexes.iter().any(|name| name == expected), "{expected}");
    }
    for expected in [
        "supervision_findings_handoff_fk_insert",
        "supervision_findings_handoff_fk_update",
        "intervention_proposals_handoff_fk_insert",
        "intervention_proposals_handoff_fk_update",
    ] {
        assert!(triggers.iter().any(|name| name == expected), "{expected}");
    }
    let now = "2026-11-25T00:00:00Z";
    sqlx::query::query(
        "INSERT INTO projects(id,repository,base_commit,created_at,identity)
         VALUES ('project','/repo','base',?1,'')",
    )
    .bind(now)
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query::query(
        "INSERT INTO actions(id,project_id,objective,provider,model,risk,status,
                              objective_sha256,created_at)
         VALUES ('action','project','objective','fake','model','R1','AUTHORIZED',?1,?2)",
    )
    .bind("a".repeat(64))
    .bind(now)
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query::query(
        "INSERT INTO campaigns(id,action_id,status,created_at)
         VALUES ('campaign','action','AUTHORIZED',?1)",
    )
    .bind(now)
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query::query(
        "INSERT INTO agent_campaign_work_units
         (campaign_id,graph_revision,unit_id,sequence,status,spec_revision,spec_sha256,
          unit_spec_json,unit_spec_sha256,paths_json,depends_on_json,run_id,attempt_id,
          candidate_id,created_at,updated_at)
         VALUES ('campaign',1,'unit-1',0,'PENDING',1,?1,'{}',?2,'[\"src\"]','[]',NULL,
                 NULL,NULL,?3,?3)",
    )
    .bind("b".repeat(64))
    .bind("c".repeat(64))
    .bind(now)
    .execute(&pool)
    .await
    .unwrap();
    assert!(
        sqlx::query::query(
            "UPDATE agent_campaign_work_units SET unit_id='unit-2'
             WHERE campaign_id='campaign' AND unit_id='unit-1'"
        )
        .execute(&pool)
        .await
        .is_err()
    );
    assert!(
        sqlx::query::query(
            "INSERT INTO agent_campaign_work_units
             (campaign_id,graph_revision,unit_id,sequence,status,spec_sha256,
              unit_spec_json,unit_spec_sha256,paths_json,depends_on_json,created_at,updated_at)
             VALUES ('campaign',1,'unit-bad',1,'UNKNOWN',?1,'{}',?2,'[]','[]',?3,?3)"
        )
        .bind("b".repeat(64))
        .bind("c".repeat(64))
        .bind(now)
        .execute(&pool)
        .await
        .is_err()
    );
    pool.close().await;
    db.close().await;
    let _ = std::fs::remove_dir_all(root);
}

#[tokio::test]
async fn migration_0106_deduplicates_pre_0104_handoff_bindings_and_enforces_fk() {
    let root = std::env::temp_dir().join(format!(
        "factory-agent-workgraph-migration-0106-{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&root);
    let (_, pool) = apply_through(&root, 105).await;
    let now = "2026-11-25T00:00:00Z";
    sqlx::query::query(
        "INSERT INTO agent_principals(identity_id,role,principal_id,created_by,created_at)
         VALUES ('identity-supervisor','supervisor','principal-supervisor','owner',?1)",
    )
    .bind(now)
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query::query(
        "INSERT INTO agent_sessions
         (session_id,campaign_id,operation_id,role,identity_id,principal_id,
          role_definition_revision,route_revision,tool_pack,state,provider,model,
          created_at,updated_at)
         VALUES ('session-supervisor','campaign','operation','supervisor',
                 'identity-supervisor','principal-supervisor',1,1,'SUPERVISION','ACTIVE',
                 'fake','model',?1,?1)",
    )
    .bind(now)
    .execute(&pool)
    .await
    .unwrap();
    for finding_id in ["finding-1", "finding-2"] {
        sqlx::query::query(
            "INSERT INTO supervision_findings
             (finding_id,campaign_id,operation_id,supervisor_session_id,trigger,category,
              severity,summary,evidence_refs_json,observed_metrics_json,hypothesis,confidence,
              proposed_intervention_id,finding_json,finding_sha256,created_at,handoff_id)
             VALUES (?1,'campaign','operation','session-supervisor','STAGE_TRANSITION',
                     'DIRECTION','INFO','summary','[]','{}','hypothesis',80,NULL,'{}',?2,?3,
                     'dup-handoff')",
        )
        .bind(finding_id)
        .bind("a".repeat(64))
        .bind(now)
        .execute(&pool)
        .await
        .unwrap();
    }
    for (proposal_id, finding_id) in [("proposal-1", "finding-1"), ("proposal-2", "finding-2")] {
        sqlx::query::query(
            "INSERT INTO intervention_proposals
             (proposal_id,finding_id,campaign_id,operation_id,decision,target_role,reason,
              expected_effect,risk,requires_owner,evidence_refs_json,proposal_json,
              proposal_sha256,state,idempotency_key,expires_at,created_at,updated_at,
              handoff_id)
             VALUES (?1,?2,'campaign','operation','PAUSE','lead','reason','effect','R1',1,
                     '[]','{}',?3,'PENDING',?4,'2026-11-25T01:00:00Z',?5,?5,'dup-handoff')",
        )
        .bind(proposal_id)
        .bind(finding_id)
        .bind("b".repeat(64))
        .bind(format!("{proposal_id}-key"))
        .bind(now)
        .execute(&pool)
        .await
        .unwrap();
    }
    pool.close().await;
    let (_, pool) = apply_through(&root, 106).await;
    let findings: Vec<(String, Option<String>)> = sqlx::query_as::query_as(
        "SELECT finding_id,handoff_id FROM supervision_findings
         WHERE finding_id IN ('finding-1','finding-2') ORDER BY finding_id",
    )
    .fetch_all(&pool)
    .await
    .unwrap();
    assert_eq!(
        findings,
        vec![
            ("finding-1".to_string(), Some("dup-handoff".to_string())),
            ("finding-2".to_string(), None),
        ]
    );
    let proposals: Vec<(String, Option<String>)> = sqlx::query_as::query_as(
        "SELECT proposal_id,handoff_id FROM intervention_proposals
         WHERE proposal_id IN ('proposal-1','proposal-2') ORDER BY proposal_id",
    )
    .fetch_all(&pool)
    .await
    .unwrap();
    assert_eq!(
        proposals,
        vec![
            ("proposal-1".to_string(), Some("dup-handoff".to_string())),
            ("proposal-2".to_string(), None),
        ]
    );
    assert!(
        sqlx::query::query(
            "INSERT INTO supervision_findings
             (finding_id,campaign_id,operation_id,supervisor_session_id,trigger,category,
              severity,summary,evidence_refs_json,observed_metrics_json,hypothesis,confidence,
              proposed_intervention_id,finding_json,finding_sha256,created_at,handoff_id)
             VALUES ('finding-3','campaign','operation','session-supervisor','STAGE_TRANSITION',
                     'DIRECTION','INFO','summary','[]','{}','hypothesis',80,NULL,'{}',?1,?2,
                     'unknown-handoff')",
        )
        .bind("a".repeat(64))
        .bind(now)
        .execute(&pool)
        .await
        .is_err()
    );
    pool.close().await;
    let _ = std::fs::remove_dir_all(root);
}

#[tokio::test]
async fn migration_0107_creates_an_immutable_v3_tool_pack() {
    let root = std::env::temp_dir().join(format!(
        "factory-agent-workgraph-migration-0107-{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&root);
    let (_, pool) = apply_through(&root, 106).await;
    pool.close().await;
    let (_, pool) = apply_through(&root, 107).await;
    let now = "2026-11-25T00:00:00Z";
    sqlx::query::query(
        "INSERT INTO projects(id,repository,base_commit,created_at)
         VALUES ('project-0107','/tmp/project-0107',?1,?2)",
    )
    .bind("a".repeat(40))
    .bind(now)
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query::query(
        "INSERT INTO actions
         (id,project_id,objective,provider,model,risk,status,objective_sha256,created_at)
         VALUES ('action-0107','project-0107','objective','fake','model','R0','DRAFT',?1,?2)",
    )
    .bind("b".repeat(64))
    .bind(now)
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query::query(
        "INSERT INTO campaigns(id,action_id,status,created_at)
         VALUES ('campaign-0107','action-0107','AUTHORIZED',?1)",
    )
    .bind(now)
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query::query(
        "INSERT INTO agent_v3_tool_packs
         (campaign_id,role,allowed_tools_json,gateway_tools_json,skills_json,source,
          created_by,created_at)
         VALUES ('campaign-0107','implementer','[\"write_file\"]','[]','[]',
                 'FROZEN_ACTION_SPEC','owner',?1)",
    )
    .bind(now)
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query::query(
        "INSERT INTO agent_v3_tool_packs
         (campaign_id,role,allowed_tools_json,gateway_tools_json,skills_json,source,
          created_by,created_at)
         VALUES ('campaign-0107','repairer','[\"write_file\"]','[]','[]',
                 'OWNER_CONFIGURED','owner',?1)",
    )
    .bind(now)
    .execute(&pool)
    .await
    .unwrap();
    let roles: Vec<(String,)> = sqlx::query_as::query_as(
        "SELECT role FROM agent_v3_tool_packs WHERE campaign_id='campaign-0107' ORDER BY role",
    )
    .fetch_all(&pool)
    .await
    .unwrap();
    assert_eq!(
        roles,
        vec![("implementer".to_string(),), ("repairer".to_string(),)],
        "one Campaign must hold both an implementer and a repairer pack"
    );
    assert!(
        sqlx::query::query(
            "INSERT INTO agent_v3_tool_packs
             (campaign_id,role,allowed_tools_json,gateway_tools_json,skills_json,source,
              created_by,created_at)
             VALUES ('campaign-0107','implementer','[\"write_file\"]','[]','[]',
                     'OWNER_CONFIGURED','owner',?1)",
        )
        .bind(now)
        .execute(&pool)
        .await
        .is_err(),
        "the (campaign,role) primary key must reject a duplicate pack"
    );
    assert!(
        sqlx::query::query(
            "UPDATE agent_v3_tool_packs SET source='OWNER_CONFIGURED'
             WHERE campaign_id='campaign-0107'",
        )
        .execute(&pool)
        .await
        .is_err(),
        "a persisted V3 tool pack must be immutable"
    );
    assert!(
        sqlx::query::query("DELETE FROM agent_v3_tool_packs WHERE campaign_id='campaign-0107'")
            .execute(&pool)
            .await
            .is_err(),
        "a persisted V3 tool pack must never be deleted"
    );
    assert!(
        sqlx::query::query(
            "INSERT INTO agent_v3_tool_packs
             (campaign_id,role,allowed_tools_json,gateway_tools_json,skills_json,source,
              created_by,created_at)
             VALUES ('unknown-campaign','implementer','[\"write_file\"]','[]','[]',
                     'FROZEN_ACTION_SPEC','owner',?1)",
        )
        .bind(now)
        .execute(&pool)
        .await
        .is_err(),
        "an unknown Campaign must be rejected by the foreign key"
    );
    pool.close().await;
    let _ = std::fs::remove_dir_all(root);
}

#[tokio::test]
async fn migration_0108_seeds_the_owner_tool_policy_and_preserves_v3_packs() {
    let root = std::env::temp_dir().join(format!(
        "factory-agent-tool-grants-migration-0108-{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&root);
    let (_, pool) = apply_through(&root, 107).await;
    let now = "2026-11-26T00:00:00Z";
    sqlx::query::query(
        "INSERT INTO projects(id,repository,base_commit,created_at)
         VALUES ('project-0108','/tmp/project-0108',?1,?2)",
    )
    .bind("a".repeat(40))
    .bind(now)
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query::query(
        "INSERT INTO actions
         (id,project_id,objective,provider,model,risk,status,objective_sha256,created_at)
         VALUES ('action-0108','project-0108','objective','fake','model','R0','DRAFT',?1,?2)",
    )
    .bind("b".repeat(64))
    .bind(now)
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query::query(
        "INSERT INTO campaigns(id,action_id,status,created_at)
         VALUES ('campaign-0108','action-0108','AUTHORIZED',?1)",
    )
    .bind(now)
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query::query(
        "INSERT INTO agent_v3_tool_packs
         (campaign_id,role,allowed_tools_json,gateway_tools_json,skills_json,source,
          created_by,created_at)
         VALUES ('campaign-0108','implementer','[\"write_file\"]','[]','[]',
                 'FROZEN_ACTION_SPEC','owner',?1)",
    )
    .bind(now)
    .execute(&pool)
    .await
    .unwrap();
    pool.close().await;

    let (_, pool) = apply_through(&root, 108).await;
    let (revision, auto, owner): (i64, String, String) = sqlx::query_as::query_as(
        "SELECT revision,auto_grant_classes_json,owner_grant_classes_json
         FROM agent_tool_grant_policy_revisions
         WHERE scope_kind='DEPLOYMENT' AND scope_id=''",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(revision, 1);
    assert!(!auto.contains("EXECUTE_ARBITRARY"));
    assert!(auto.contains("EXTERNAL_SIDE_EFFECT"));
    assert!(!auto.contains("NETWORK"));
    assert_eq!(owner, "[\"NETWORK\",\"SECRETS\",\"EXECUTE_ARBITRARY\"]");
    let (sources,): (i64,) =
        sqlx::query_as::query_as("SELECT COUNT(*) FROM agent_tool_catalog_sources")
            .fetch_one(&pool)
            .await
            .unwrap();
    assert!(sources >= 5);
    let (tools,): (i64,) =
        sqlx::query_as::query_as("SELECT COUNT(*) FROM agent_tool_catalog_entries")
            .fetch_one(&pool)
            .await
            .unwrap();
    assert!(tools >= 10);
    let (pack,): (String,) = sqlx::query_as::query_as(
        "SELECT allowed_tools_json FROM agent_v3_tool_packs WHERE campaign_id='campaign-0108'",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(pack, "[\"write_file\"]");
    assert!(
        sqlx::query::query(
            "UPDATE agent_tool_grant_policy_revisions SET grant_ttl_secs=1
             WHERE scope_kind='DEPLOYMENT' AND scope_id='' AND revision=1",
        )
        .execute(&pool)
        .await
        .is_err(),
        "policy revisions are immutable"
    );
    pool.close().await;
    let _ = std::fs::remove_dir_all(root);
}

#[tokio::test]
async fn migration_0109_adds_the_replan_handoff_fence_without_rewriting_0108() {
    let root = std::env::temp_dir().join(format!(
        "factory-agent-tool-replan-migration-0109-{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&root);
    let (_, pool) = apply_through(&root, 108).await;
    let before: Vec<(String,)> =
        sqlx::query_as::query_as("SELECT name FROM pragma_table_info('agent_tool_requests')")
            .fetch_all(&pool)
            .await
            .unwrap();
    assert!(!before.iter().any(|(name,)| name == "replan_handoff_id"));
    pool.close().await;

    let (_, pool) = apply_through(&root, 109).await;
    let after: Vec<(String,)> =
        sqlx::query_as::query_as("SELECT name FROM pragma_table_info('agent_tool_requests')")
            .fetch_all(&pool)
            .await
            .unwrap();
    assert!(after.iter().any(|(name,)| name == "replan_handoff_id"));
    assert!(after.iter().any(|(name,)| name == "replan_dispatch_token"));
    let foreign_keys: Vec<(String, String)> = sqlx::query_as::query_as(
        "SELECT \"table\", \"from\" FROM pragma_foreign_key_list('agent_tool_requests')",
    )
    .fetch_all(&pool)
    .await
    .unwrap();
    assert!(
        foreign_keys
            .iter()
            .any(|(table, from)| table == "agent_handoffs" && from == "replan_handoff_id"),
        "replan_handoff_id must reference agent_handoffs"
    );
    pool.close().await;
    let _ = std::fs::remove_dir_all(root);
}
