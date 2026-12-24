//! Deterministic Refactor 2 integration evidence (R2-5).
//!
//! These tests cross public APIs only: canonical Gate receipt validation with
//! deterministic review floors, portable configuration `thinking` roundtrips,
//! migration 0125 fresh/upgrade behavior for reviewer override thinking,
//! frozen intake/planning bundles without free prompt constructors, and
//! negative receipt shapes. Tests whose contract only lands after R2-1/R2-2
//! integration are marked `#[ignore]` with the exact pending reason and must be
//! enabled once those branches are integrated.
//!
//! They are deterministic static/persistence evidence, not independent
//! acceptance.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use chrono::Utc;
use factory_native::agent_assets::{ACTION_SPECS, BundleOptions, action_spec, compose_bundle};
use factory_native::agent_roles::{AgentThinking, ReviewerSpecialization};
use factory_native::agent_runtime::review_fleet::{
    REVIEW_COMBINED_RECEIPT_SCHEMA, REVIEW_RECEIPT_SCHEMA, ReviewEvidence, ReviewEvidenceRef,
    ReviewReceipt, ReviewResult, validate_review_gate_receipts,
};
use factory_native::agentic::Assurance;
use factory_native::db::Database;
use factory_native::execution_profile::{ReviewMode, ReviewPolicy};
use factory_native::lead::RiskClass;
use factory_native::output_contracts::{
    self, CombinedReviewReceipt, ReviewRouteEvidence, SCHEMA_COMBINED_REVIEW_RECEIPT,
};
use factory_native::planning::route::{ReviewFloorInput, deterministic_review_floor};
use factory_native::planning::{PlanningLane, ReviewerPlan, ReviewerRole};
use factory_native::portable_config::PortableConfig;
use serde_json::{Value, json};
use sqlx_sqlite::{SqliteConnectOptions, SqlitePoolOptions};

fn temp_root(label: &str) -> PathBuf {
    let root = std::env::temp_dir().join(format!(
        "factory-r2-5-{label}-{}-{}",
        std::process::id(),
        uuid::Uuid::new_v4()
    ));
    std::fs::create_dir_all(&root).unwrap();
    root
}

fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("..")
}

fn read_repo_file(relative: &str) -> String {
    std::fs::read_to_string(repo_root().join(relative))
        .unwrap_or_else(|error| panic!("failed to read {relative}: {error}"))
}

fn reviewer_plan(roles: &[ReviewerRole]) -> ReviewerPlan {
    ReviewerPlan {
        roles: roles.to_vec(),
        required: roles.to_vec(),
        independent_principals: true,
    }
}

fn roles_for_floor(floor: &ReviewPolicy) -> Vec<ReviewerRole> {
    let mut seen = BTreeSet::new();
    let mut roles = Vec::new();
    for specialization in &floor.required_specializations {
        let role = ReviewerRole::from(*specialization);
        if seen.insert(role) {
            roles.push(role);
        }
    }
    roles.sort();
    roles
}

fn review_receipt(
    role: ReviewerRole,
    session: &str,
    principal: &str,
    candidate_sha: &str,
) -> ReviewReceipt {
    let contract = output_contracts::contract("reviewer", "review").unwrap();
    ReviewReceipt {
        schema: REVIEW_RECEIPT_SCHEMA.into(),
        receipt_id: format!("receipt-{}-{session}", role.as_str()),
        campaign_id: "campaign-1".into(),
        operation_id: "operation-1".into(),
        reviewer_mode: output_contracts::ReviewMode::Independent,
        reviewer_role: role,
        reviewer_session_id: session.into(),
        reviewer_principal_id: principal.into(),
        candidate_sha: candidate_sha.into(),
        spec_revision: 1,
        work_graph_revision: 1,
        route: ReviewRouteEvidence {
            provider: "opencode-go".into(),
            model: "deepseek-v4.1-flash".into(),
            route_revision: 1,
        },
        bundle_sha256: "b".repeat(64),
        schema_sha256: contract.schema_sha256.clone(),
        result: ReviewResult::Pass,
        evidence: ReviewEvidence::Executed,
        evidence_refs: vec![ReviewEvidenceRef {
            reference: "diff:1".into(),
            sha256: "c".repeat(64),
        }],
        findings: Vec::new(),
    }
}

fn combined_receipt(
    specializations: Vec<ReviewerRole>,
    principal: &str,
    candidate_sha: &str,
) -> CombinedReviewReceipt {
    let contract = output_contracts::contract("reviewer", "combined-review").unwrap();
    CombinedReviewReceipt {
        schema: SCHEMA_COMBINED_REVIEW_RECEIPT.into(),
        receipt_id: "combined-receipt-1".into(),
        campaign_id: "campaign-1".into(),
        operation_id: "operation-1".into(),
        reviewer_mode: output_contracts::ReviewMode::Combined,
        specializations,
        reviewer_session_id: "combined-session-1".into(),
        reviewer_principal_id: principal.into(),
        candidate_sha: candidate_sha.into(),
        spec_revision: 1,
        work_graph_revision: 1,
        route: ReviewRouteEvidence {
            provider: "opencode-go".into(),
            model: "deepseek-v4.1-flash".into(),
            route_revision: 1,
        },
        bundle_sha256: "b".repeat(64),
        schema_sha256: contract.schema_sha256.clone(),
        result: ReviewResult::Pass,
        evidence: ReviewEvidence::Executed,
        evidence_refs: vec![ReviewEvidenceRef {
            reference: "diff:1".into(),
            sha256: "c".repeat(64),
        }],
        findings: Vec::new(),
    }
}

fn copy_migrations_through(root: &Path, maximum: u32) -> PathBuf {
    let migrations = root.join("migrations");
    std::fs::create_dir_all(&migrations).unwrap();
    let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("../migrations");
    for entry in std::fs::read_dir(source).unwrap() {
        let entry = entry.unwrap();
        let name = entry.file_name();
        let name = name.to_string_lossy();
        let Some(version) = name
            .split_once('_')
            .and_then(|(prefix, _)| prefix.parse::<u32>().ok())
        else {
            continue;
        };
        if version > 0 && version <= maximum && name.ends_with(".sql") {
            std::fs::copy(entry.path(), migrations.join(name.as_ref())).unwrap();
        }
    }
    migrations
}

#[test]
fn canonical_gate_receipts_combined_independent_and_legacy_combinations_fail_closed() {
    let low_input = ReviewFloorInput::new(PlanningLane::Direct, Assurance::Standard, RiskClass::R0);
    let low_floor = deterministic_review_floor(&low_input);
    assert_eq!(low_floor.minimum_mode, ReviewMode::Combined);
    let low_roles = roles_for_floor(&low_floor);
    assert_eq!(
        low_roles,
        vec![ReviewerRole::Functional, ReviewerRole::CodeQuality]
    );
    let low_plan = reviewer_plan(&low_roles);
    let candidate_sha = "a".repeat(40);

    // No receipt at all and no combined receipt is rejected.
    assert_eq!(
        validate_review_gate_receipts(&low_floor, &low_plan, &[], None, "implementer-principal",)
            .unwrap_err()
            .code(),
        "REVIEW_RECEIPT_NOT_PERSISTED"
    );

    let combined = combined_receipt(low_roles.clone(), "reviewer-principal", &candidate_sha);
    let (mode, independent) = validate_review_gate_receipts(
        &low_floor,
        &low_plan,
        &[],
        Some(&combined),
        "implementer-principal",
    )
    .unwrap();
    assert_eq!(mode, ReviewMode::Combined);
    assert!(!independent, "COMBINED is never reported as independent");

    // Mixing an independent receipt with a combined receipt is rejected.
    let independent_receipt = review_receipt(
        ReviewerRole::Functional,
        "reviewer-session-1",
        "reviewer-principal-1",
        &candidate_sha,
    );
    assert_eq!(
        validate_review_gate_receipts(
            &low_floor,
            &low_plan,
            std::slice::from_ref(&independent_receipt),
            Some(&combined),
            "implementer-principal",
        )
        .unwrap_err()
        .code(),
        "REVIEW_RECEIPT_INVALID"
    );

    // A combined receipt declaring INDEPENDENT mode is rejected by the strict
    // combined-review schema before aggregation (canonical code
    // REVIEW_RECEIPT_INVALID).
    let mut wrong_mode = combined.clone();
    wrong_mode.reviewer_mode = output_contracts::ReviewMode::Independent;
    assert_eq!(
        validate_review_gate_receipts(
            &low_floor,
            &low_plan,
            &[],
            Some(&wrong_mode),
            "implementer-principal",
        )
        .unwrap_err()
        .code(),
        "REVIEW_RECEIPT_INVALID"
    );

    // Missing, duplicated or extra specializations do not match the plan.
    let mut incomplete = combined.clone();
    incomplete.specializations = vec![ReviewerRole::Functional];
    assert_eq!(
        validate_review_gate_receipts(
            &low_floor,
            &low_plan,
            &[],
            Some(&incomplete),
            "implementer-principal",
        )
        .unwrap_err()
        .code(),
        "REVIEW_PLAN_INCOMPLETE"
    );
    let single_role_plan = reviewer_plan(&[ReviewerRole::Functional]);
    let mut duplicate_specialization = combined.clone();
    duplicate_specialization.specializations =
        vec![ReviewerRole::Functional, ReviewerRole::Functional];
    // Duplicate specializations are rejected by the strict combined schema
    // before the Gate compares the plan.
    assert_eq!(
        validate_review_gate_receipts(
            &low_floor,
            &single_role_plan,
            &[],
            Some(&duplicate_specialization),
            "implementer-principal",
        )
        .unwrap_err()
        .code(),
        "REVIEW_RECEIPT_INVALID"
    );
    let mut extra = combined.clone();
    extra.specializations.push(ReviewerRole::Security);
    assert_eq!(
        validate_review_gate_receipts(
            &low_floor,
            &low_plan,
            &[],
            Some(&extra),
            "implementer-principal",
        )
        .unwrap_err()
        .code(),
        "REVIEW_PLAN_INCOMPLETE"
    );

    // The implementer can never be the combined reviewer.
    let self_combined =
        combined_receipt(low_roles.clone(), "implementer-principal", &candidate_sha);
    assert_eq!(
        validate_review_gate_receipts(
            &low_floor,
            &low_plan,
            &[],
            Some(&self_combined),
            "implementer-principal",
        )
        .unwrap_err()
        .code(),
        "REVIEWER_INDEPENDENCE_REQUIRED"
    );

    // Independent receipts are accepted even under a COMBINED floor and are
    // reported as independent.
    let mut receipts = Vec::new();
    for (index, role) in low_roles.iter().enumerate() {
        receipts.push(review_receipt(
            *role,
            &format!("independent-session-{index}"),
            &format!("independent-principal-{index}"),
            &candidate_sha,
        ));
    }
    let (mode, independent) = validate_review_gate_receipts(
        &low_floor,
        &low_plan,
        &receipts,
        None,
        "implementer-principal",
    )
    .unwrap();
    assert_eq!(mode, ReviewMode::Independent);
    assert!(independent);

    // An independent receipt type that declares COMBINED is rejected before
    // aggregation.
    let mut wrong_independent_mode = independent_receipt.clone();
    wrong_independent_mode.reviewer_mode = output_contracts::ReviewMode::Combined;
    assert_eq!(
        validate_review_gate_receipts(
            &low_floor,
            &low_plan,
            &[wrong_independent_mode],
            None,
            "implementer-principal",
        )
        .unwrap_err()
        .code(),
        "REVIEW_RECEIPT_INVALID"
    );

    // Duplicate receipt ids and unrequired specializations are rejected.
    let mut duplicate_id = receipts.clone();
    duplicate_id[1].receipt_id = duplicate_id[0].receipt_id.clone();
    assert_eq!(
        validate_review_gate_receipts(
            &low_floor,
            &low_plan,
            &duplicate_id,
            None,
            "implementer-principal",
        )
        .unwrap_err()
        .code(),
        "REVIEW_RECEIPT_INVALID"
    );
    let extra_receipt = review_receipt(
        ReviewerRole::Security,
        "security-session",
        "security-principal",
        &candidate_sha,
    );
    assert_eq!(
        validate_review_gate_receipts(
            &low_floor,
            &low_plan,
            &[extra_receipt],
            None,
            "implementer-principal",
        )
        .unwrap_err()
        .code(),
        "REVIEW_RECEIPT_INVALID"
    );

    // A floor hardened by the project policy cannot be lowered; an INDEPENDENT
    // floor rejects a COMBINED receipt.
    let mut hardened_input =
        ReviewFloorInput::new(PlanningLane::Direct, Assurance::Standard, RiskClass::R0);
    hardened_input.project_policy = ReviewPolicy {
        minimum_mode: ReviewMode::Independent,
        required_specializations: vec![ReviewerSpecialization::Security],
    };
    let hardened = deterministic_review_floor(&hardened_input);
    assert_eq!(hardened.minimum_mode, ReviewMode::Independent);
    assert!(
        hardened
            .required_specializations
            .contains(&ReviewerSpecialization::Security)
    );
    let hardened_roles = roles_for_floor(&hardened);
    let hardened_plan = reviewer_plan(&hardened_roles);
    let hardened_combined =
        combined_receipt(hardened_roles.clone(), "reviewer-principal", &candidate_sha);
    assert_eq!(
        validate_review_gate_receipts(
            &hardened,
            &hardened_plan,
            &[],
            Some(&hardened_combined),
            "implementer-principal",
        )
        .unwrap_err()
        .code(),
        "REVIEWER_INDEPENDENCE_REQUIRED"
    );
    // Distinct sessions/principals are mandatory for independent receipts.
    let mut hardened_receipts = Vec::new();
    for (index, role) in hardened_roles.iter().enumerate() {
        hardened_receipts.push(review_receipt(
            *role,
            &format!("hardened-session-{index}"),
            &format!("hardened-principal-{index}"),
            &candidate_sha,
        ));
    }
    let (mode, independent) = validate_review_gate_receipts(
        &hardened,
        &hardened_plan,
        &hardened_receipts,
        None,
        "implementer-principal",
    )
    .unwrap();
    assert_eq!(mode, ReviewMode::Independent);
    assert!(independent);
    hardened_receipts[1].reviewer_session_id = hardened_receipts[0].reviewer_session_id.clone();
    assert_eq!(
        validate_review_gate_receipts(
            &hardened,
            &hardened_plan,
            &hardened_receipts,
            None,
            "implementer-principal",
        )
        .unwrap_err()
        .code(),
        "REVIEWER_INDEPENDENCE_REQUIRED"
    );

    // ReviewPolicy::harden_with only moves upward.
    let mut policy = ReviewPolicy::default();
    assert_eq!(policy.minimum_mode, ReviewMode::Combined);
    policy.harden_with(&ReviewPolicy {
        minimum_mode: ReviewMode::Independent,
        required_specializations: vec![ReviewerSpecialization::Testing],
    });
    assert_eq!(policy.minimum_mode, ReviewMode::Independent);
    assert_eq!(
        policy.required_specializations,
        vec![ReviewerSpecialization::Testing]
    );
    policy.harden_with(&ReviewPolicy::default());
    assert_eq!(policy.minimum_mode, ReviewMode::Independent);
    assert_eq!(
        policy.required_specializations,
        vec![ReviewerSpecialization::Testing]
    );
}

#[test]
fn quality_gate_receipt_types_reject_legacy_fields() {
    let candidate_sha = "a".repeat(40);
    let receipt = review_receipt(
        ReviewerRole::Functional,
        "reviewer-session-1",
        "reviewer-principal-1",
        &candidate_sha,
    );
    let mut value = serde_json::to_value(&receipt).unwrap();
    for legacy_field in [
        concat!("semantic", "Reviewer"),
        "mechanism",
        "modelReservationId",
        "approval",
    ] {
        let mut legacy = value.clone();
        legacy[legacy_field] = json!(true);
        assert!(
            serde_json::from_value::<ReviewReceipt>(legacy).is_err(),
            "{legacy_field} must be rejected by the canonical review receipt"
        );
    }
    value["unexpected"] = json!("x");
    assert!(serde_json::from_value::<ReviewReceipt>(value).is_err());

    let combined = combined_receipt(
        vec![ReviewerRole::Functional, ReviewerRole::CodeQuality],
        "reviewer-principal-1",
        &candidate_sha,
    );
    let mut combined_value = serde_json::to_value(&combined).unwrap();
    combined_value[concat!("semantic", "Reviewer")] = json!(true);
    assert!(serde_json::from_value::<CombinedReviewReceipt>(combined_value).is_err());

    // The domain Gate receipt type also rejects legacy model provenance fields.
    let gate_receipt = factory_native::quality::ReviewerReceipt {
        receipt_id: "gate-receipt-1".into(),
        principal_id: "reviewer-principal-1".into(),
        action_spec_hash: "a".repeat(64),
        candidate_commit_sha: "b".repeat(40),
        candidate_tree_sha: "c".repeat(40),
        result: factory_native::quality::ReceiptResult::Pass,
        evidence: factory_native::quality::EvidenceKind::Executed,
    };
    let mut gate_value = serde_json::to_value(&gate_receipt).unwrap();
    gate_value["mechanism"] = json!("MODEL");
    gate_value[concat!("semantic", "Reviewer")] = json!(true);
    assert!(
        serde_json::from_value::<factory_native::quality::ReviewerReceipt>(gate_value).is_err()
    );

    // Combined receipt schema constant matches the output contract.
    let contract = output_contracts::contract("reviewer", "combined-review").unwrap();
    assert_eq!(REVIEW_COMBINED_RECEIPT_SCHEMA, contract.schema_id);
    assert_eq!(SCHEMA_COMBINED_REVIEW_RECEIPT, contract.schema_id);
}

#[test]
fn portable_config_thinking_roundtrip_and_reviewer_overrides() {
    let raw = read_repo_file("factory.example.json");
    let config = PortableConfig::import_json(&raw).expect("factory.example.json is canonical");

    for role in [
        "lead",
        "triage",
        "planner",
        "spec_manager",
        "explorer",
        "librarian",
        "implementer",
        "repairer",
        "operation_manager",
    ] {
        let route = config.agents.routes.route(role).unwrap();
        assert_eq!(
            route.thinking,
            AgentThinking::Medium,
            "{role} keeps explicit medium thinking"
        );
    }
    let base_reviewer = config.agents.routes.reviewer.as_ref().unwrap();
    assert_eq!(base_reviewer.thinking, AgentThinking::Medium);
    let security = config
        .agents
        .routes
        .reviewer_route_for(ReviewerSpecialization::Security)
        .unwrap();
    assert_eq!(security.provider, "codex");
    assert_eq!(security.model, "gpt-6-luna");
    assert_eq!(security.thinking, AgentThinking::High);
    for specialization in [
        ReviewerSpecialization::Functional,
        ReviewerSpecialization::Architecture,
        ReviewerSpecialization::CodeQuality,
        ReviewerSpecialization::Testing,
        ReviewerSpecialization::Operability,
    ] {
        let inherited = config
            .agents
            .routes
            .reviewer_route_for(specialization)
            .unwrap();
        assert_eq!(inherited, base_reviewer.base_route());
        assert_eq!(inherited.thinking, AgentThinking::Medium);
    }

    let exported = config.export_json().unwrap();
    let value: Value = serde_json::from_str(&exported).unwrap();
    for role in [
        "lead",
        "triage",
        "planner",
        "spec_manager",
        "explorer",
        "librarian",
        "implementer",
        "repairer",
        "operation_manager",
    ] {
        assert_eq!(value["agents"]["routes"][role]["thinking"], "medium");
    }
    assert_eq!(value["agents"]["routes"]["reviewer"]["thinking"], "medium");
    assert_eq!(
        value["agents"]["routes"]["reviewer"]["specializationOverrides"]["security"]["thinking"],
        "high"
    );

    // Canonical export roundtrips byte-for-byte with thinking intact.
    let imported = PortableConfig::import_json(&exported).unwrap();
    assert_eq!(imported.export_json().unwrap(), exported);
    assert_eq!(
        imported
            .agents
            .routes
            .reviewer_route_for(ReviewerSpecialization::Security)
            .unwrap()
            .thinking,
        AgentThinking::High
    );

    // Missing or invalid thinking values fail closed.
    let mut missing = value.clone();
    missing["agents"]["routes"]["lead"]
        .as_object_mut()
        .unwrap()
        .remove("thinking");
    assert!(PortableConfig::import_json(&missing.to_string()).is_err());
    let mut missing_override = value.clone();
    missing_override["agents"]["routes"]["reviewer"]["specializationOverrides"]["security"]
        .as_object_mut()
        .unwrap()
        .remove("thinking");
    assert!(PortableConfig::import_json(&missing_override.to_string()).is_err());
    let mut invalid = value.clone();
    invalid["agents"]["routes"]["planner"]["thinking"] = json!("EXTREME");
    assert!(PortableConfig::import_json(&invalid.to_string()).is_err());
    let mut invalid_override = value;
    invalid_override["agents"]["routes"]["reviewer"]["specializationOverrides"]["security"]["thinking"] =
        json!("EXTREME");
    assert!(PortableConfig::import_json(&invalid_override.to_string()).is_err());
}

#[tokio::test]
async fn migration_0125_fresh_and_upgrade_preserve_reviewer_override_thinking() {
    // Fresh database: migration 0125 adds the thinking column with DEFAULT and
    // the CHECK constraint, and overrides persist thinking across reopen.
    let fresh_root = temp_root("migration-0125-fresh");
    let fresh_path = fresh_root.join("factory.sqlite");
    let fresh = Database::open(&fresh_path).await.unwrap();
    let security = fresh
        .set_agent_reviewer_route_override(
            ReviewerSpecialization::Security,
            "codex",
            "gpt-6-luna",
            AgentThinking::High,
            None,
            "owner",
        )
        .await
        .unwrap();
    assert_eq!(security.thinking, AgentThinking::High);
    assert_eq!(security.revision, 1);
    let functional = fresh
        .set_agent_reviewer_route_override(
            ReviewerSpecialization::Functional,
            "opencode-go",
            "deepseek-v4.1-flash",
            AgentThinking::Low,
            None,
            "owner",
        )
        .await
        .unwrap();
    assert_eq!(functional.thinking, AgentThinking::Low);
    fresh.close().await;

    let pool = SqlitePoolOptions::new()
        .max_connections(1)
        .connect_with(
            SqliteConnectOptions::new()
                .filename(&fresh_path)
                .foreign_keys(true),
        )
        .await
        .unwrap();
    for version in [123_i64, 124_i64, 125_i64] {
        let applied: i64 = sqlx::query_scalar::query_scalar(
            "SELECT COUNT(*) FROM _sqlx_migrations WHERE version=?1 AND success=1",
        )
        .bind(version)
        .fetch_one(&pool)
        .await
        .unwrap();
        assert_eq!(applied, 1, "migration {version} must be applied");
    }
    let columns: Vec<(String, i64, Option<String>)> = sqlx::query_as::query_as(
        "SELECT name, \"notnull\", dflt_value FROM pragma_table_info('agent_reviewer_route_override_revisions')",
    )
    .fetch_all(&pool)
    .await
    .unwrap();
    let thinking = columns
        .iter()
        .find(|(name, _, _)| name == "thinking")
        .expect("migration 0125 must add the thinking column");
    assert_eq!(thinking.1, 1, "thinking is NOT NULL");
    assert!(
        thinking
            .2
            .as_deref()
            .is_some_and(|default| default.contains("DEFAULT")),
        "thinking default must be DEFAULT: {:?}",
        thinking.2
    );
    let invalid = sqlx::query::query(
        "INSERT INTO agent_reviewer_route_override_revisions
         (specialization,revision,source,provider,model,thinking,actor,created_at)
         VALUES ('testing',1,'EXPLICIT','codex','gpt-6-luna','EXTREME','owner','2026-12-23T00:00:00Z')",
    )
    .execute(&pool)
    .await;
    assert!(
        invalid.is_err(),
        "CHECK constraint must reject invalid thinking"
    );
    pool.close().await;

    let reopened = Database::open(&fresh_path).await.unwrap();
    let overrides = reopened.agent_reviewer_route_overrides().await.unwrap();
    assert_eq!(
        overrides[&ReviewerSpecialization::Security].thinking,
        AgentThinking::High
    );
    assert_eq!(
        overrides[&ReviewerSpecialization::Functional].thinking,
        AgentThinking::Low
    );
    assert!(
        reopened
            .clear_agent_reviewer_route_override(
                ReviewerSpecialization::Functional,
                Some(1),
                "owner",
            )
            .await
            .unwrap()
    );
    reopened.close().await;
    let reopened_again = Database::open(&fresh_path).await.unwrap();
    let overrides_after_clear = reopened_again
        .agent_reviewer_route_overrides()
        .await
        .unwrap();
    assert!(!overrides_after_clear.contains_key(&ReviewerSpecialization::Functional));
    assert_eq!(
        overrides_after_clear[&ReviewerSpecialization::Security].thinking,
        AgentThinking::High
    );
    reopened_again.close().await;
    let _ = std::fs::remove_dir_all(fresh_root);

    // Upgrade path: a 0124 database with an existing override row keeps the
    // row and inherits thinking = DEFAULT when 0125 is applied.
    let upgrade_root = temp_root("migration-0125-upgrade");
    let migrations = copy_migrations_through(&upgrade_root, 124);
    let upgrade_path = upgrade_root.join("factory.sqlite");
    let legacy_pool = SqlitePoolOptions::new()
        .max_connections(1)
        .connect_with(
            SqliteConnectOptions::new()
                .filename(&upgrade_path)
                .create_if_missing(true)
                .foreign_keys(true),
        )
        .await
        .unwrap();
    sqlx::migrate::Migrator::new(migrations.as_path())
        .await
        .unwrap()
        .run(&legacy_pool)
        .await
        .unwrap();
    let pre_columns: Vec<(String,)> = sqlx::query_as::query_as(
        "SELECT name FROM pragma_table_info('agent_reviewer_route_override_revisions')",
    )
    .fetch_all(&legacy_pool)
    .await
    .unwrap();
    assert!(
        !pre_columns.iter().any(|(name,)| name == "thinking"),
        "pre-0125 schema must not yet have thinking"
    );
    let now = Utc::now().to_rfc3339();
    sqlx::query::query(
        "INSERT INTO agent_reviewer_route_override_revisions
         (specialization,revision,source,provider,model,actor,created_at)
         VALUES ('security',1,'EXPLICIT','codex','gpt-6-luna','owner',?1)",
    )
    .bind(&now)
    .execute(&legacy_pool)
    .await
    .unwrap();
    sqlx::query::query(
        "INSERT INTO agent_reviewer_route_override_heads
         (specialization,current_revision,source,updated_at)
         VALUES ('security',1,'EXPLICIT',?1)",
    )
    .bind(&now)
    .execute(&legacy_pool)
    .await
    .unwrap();
    legacy_pool.close().await;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&upgrade_path, std::fs::Permissions::from_mode(0o600)).unwrap();
    }

    let upgraded = Database::open(&upgrade_path).await.unwrap();
    let overrides = upgraded.agent_reviewer_route_overrides().await.unwrap();
    let migrated = &overrides[&ReviewerSpecialization::Security];
    assert_eq!(migrated.provider, "codex");
    assert_eq!(migrated.model, "gpt-6-luna");
    assert_eq!(
        migrated.thinking,
        AgentThinking::Default,
        "existing override rows inherit the canonical DEFAULT effort"
    );
    upgraded.close().await;
    let upgraded_pool = SqlitePoolOptions::new()
        .max_connections(1)
        .connect_with(
            SqliteConnectOptions::new()
                .filename(&upgrade_path)
                .foreign_keys(true),
        )
        .await
        .unwrap();
    let applied: i64 = sqlx::query_scalar::query_scalar(
        "SELECT COUNT(*) FROM _sqlx_migrations WHERE version=125 AND success=1",
    )
    .fetch_one(&upgraded_pool)
    .await
    .unwrap();
    assert_eq!(applied, 1);
    upgraded_pool.close().await;
    let _ = std::fs::remove_dir_all(upgrade_root);
}

#[test]
fn intake_and_planning_actions_compose_frozen_bundles_without_free_prompt_constructors() {
    let intake_planning_actions = [
        ("triage", "assess"),
        ("planner", "work-graph"),
        ("planner", "plan-consistency"),
        ("planner", "stack-architecture"),
        ("planner", "environment-review"),
        ("spec_manager", "specify"),
        ("explorer", "explore"),
        ("librarian", "research"),
        ("librarian", "skill-author"),
        ("librarian", "source-license-review"),
    ];
    for (role, action) in intake_planning_actions {
        let spec = action_spec(role, action)
            .unwrap_or_else(|| panic!("missing canonical action spec {role}/{action}"));
        assert!(
            ACTION_SPECS
                .iter()
                .any(|entry| entry.role == role && entry.action == action),
            "action spec {role}/{action} must be code-owned"
        );
        let contract = output_contracts::contract(role, action)
            .unwrap_or_else(|| panic!("missing output contract {role}/{action}"));
        assert_eq!(spec.output_schema, contract.schema_id);
        let bundle = compose_bundle(
            role,
            action,
            &BundleOptions {
                repo_operations: false,
                reviewer_specialization: None,
                domain_skills: Vec::new(),
                context_json: r#"{"objective":"bounded refactor check"}"#.into(),
                schema_id: contract.schema_id.into(),
                schema_json: contract.schema_text().unwrap(),
                schema_sha256: contract.schema_sha256.clone(),
            },
        )
        .unwrap_or_else(|error| panic!("compose_bundle failed for {role}/{action}: {error}"));
        bundle.verify_frozen().unwrap();
        assert_eq!(bundle.role, role);
        assert_eq!(bundle.action, action);
        assert_eq!(bundle.schema_id, contract.schema_id);
        assert_eq!(bundle.schema_sha256, contract.schema_sha256);
        assert!(!bundle.revision.is_empty());
        assert!(!bundle.system_prompt.trim().is_empty());
        assert!(!bundle.system_prompt.contains("You are the bounded"));
        assert_eq!(
            bundle.component_hashes.get("output_schema"),
            Some(&contract.schema_sha256)
        );
    }

    // The retired planning prompt module was removed or exposes no free-form
    // constructor.
    let planning_prompts_path = repo_root().join("native/src/planning/prompts.rs");
    if planning_prompts_path.exists() {
        let planning_prompts = std::fs::read_to_string(&planning_prompts_path).unwrap();
        assert!(!planning_prompts.contains("You are the bounded"));
        assert!(!planning_prompts.contains("format!("));
        assert!(!planning_prompts.lines().any(|line| {
            let trimmed = line.trim_start();
            trimmed.starts_with("pub fn") || trimmed.starts_with("pub(crate) fn")
        }));
    }
}

#[test]
fn r2_1_removes_semantic_toggle_legacy_route_and_gate_uses_canonical_validation() {
    let runtime_settings = read_repo_file("native/src/db/runtime_settings.rs");
    assert!(
        !runtime_settings.contains("semantic_review_enabled"),
        "the runtime settings store must not carry the retired semantic-review toggle"
    );
    assert!(
        !runtime_settings.contains("semanticReviewEnabled"),
        "the runtime settings store must not carry the retired semantic-review toggle"
    );
    assert!(runtime_settings.contains("RuntimeConfigUpdate"));
    assert!(runtime_settings.contains("FactorySettings"));

    let core = read_repo_file("native/src/bin/core.rs");
    assert!(!core.contains("semantic_review_enabled"));
    assert!(!core.contains("semanticReviewEnabled"));
    assert!(
        !core.contains("post(quality_receipt)"),
        "the legacy POST /quality/receipts route must not be served"
    );
    assert!(
        !core.contains("async fn quality_receipt("),
        "the legacy quality_receipt handler must be removed"
    );

    let db_quality = read_repo_file("native/src/db/quality.rs");
    assert!(!db_quality.contains(concat!("SEMANTIC_", "REVIEWER")));
    assert!(!db_quality.contains(concat!("Semantic", "Reviewer")));
    assert!(
        db_quality.contains("validate_review_gate_receipts"),
        "the canonical Gate must validate reviewer receipts through validate_review_gate_receipts"
    );
}

#[test]
fn r2_2_lead_model_core_and_planning_prompts_have_no_free_role_prompts() {
    let planning_prompts_path = repo_root().join("native/src/planning/prompts.rs");
    if planning_prompts_path.exists() {
        let planning_prompts = std::fs::read_to_string(&planning_prompts_path).unwrap();
        assert!(!planning_prompts.contains("You are the bounded"));
        assert!(!planning_prompts.contains("format!("));
        assert!(!planning_prompts.lines().any(|line| {
            let trimmed = line.trim_start();
            trimmed.starts_with("pub fn") || trimmed.starts_with("pub(crate) fn")
        }));
    }

    let lead_model = read_repo_file("native/src/lead_model.rs");
    assert!(!lead_model.contains("You are the bounded"));
    assert!(!lead_model.contains("system_prompt: format!"));
    for builder in [
        "fn assessment_prompt",
        "fn environment_review_prompt",
        "fn license_evidence_review_prompt",
    ] {
        assert!(
            !lead_model.contains(builder),
            "free role prompt builder survives: {builder}"
        );
    }

    let core = read_repo_file("native/src/bin/core.rs");
    assert!(!core.contains("You are the bounded"));
    assert!(!core.contains("system_prompt = format!"));
    assert!(!core.contains("system_prompt: format!"));
    assert!(!core.contains("prompt: format!"));
    let builder = "fn stack_selection_system_prompt";
    assert!(
        !core.contains(builder),
        "free role prompt builder survives: {builder}"
    );
}
