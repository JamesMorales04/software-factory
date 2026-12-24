//! Deterministic integration evidence for the agent-execution cutover.
//!
//! These tests cross module boundaries using public APIs only (no paid
//! inference, no Compose/Podman, no host prerequisites): output-contract
//! registry/assets, KnowledgeGap -> KnowledgePack -> SkillProposal ->
//! immutable SkillRevision -> SkillResolver -> frozen bundle, deterministic
//! review floor/plan/Gate receipts and specialization overrides, repair
//! authorization, Operation Manager triggers, portable configuration and fresh
//! / upgraded persistence paths (0123/0124). They are deterministic evidence,
//! not independent acceptance.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use chrono::Utc;
use factory_native::agent_assets::{ACTION_SPECS, BundleOptions, assert_contract, compose_bundle};
use factory_native::agent_roles::AgentThinking;
use factory_native::agent_roles::{
    AgentSupervisorPolicy, AgentSupervisorTriggers, ReviewerSpecialization,
    SupervisorInterventionMode,
};
use factory_native::agent_runtime::review_fleet::{
    ReviewEvidence, ReviewEvidenceRef, ReviewReceipt, ReviewResult, validate_review_gate_receipts,
};
use factory_native::agent_runtime::supervisor::{
    NoProgressSnapshot, NoProgressState, SupervisionCategory, SupervisionEvidence,
    SupervisionFinding, SupervisionSeverity, SupervisionTrigger, SupervisorEvent, SupervisorLedger,
    SupervisorModelOutput, admit_supervisor_output, no_progress_state, trigger_fires,
};
use factory_native::agentic::Assurance;
use factory_native::autonomy::{RepairDecision, RepairRequest, authorize_repair, score_findings};
use factory_native::db::Database;
use factory_native::execution_policy::AutonomyPolicy;
use factory_native::execution_profile::{ReviewMode, ReviewPolicy};
use factory_native::knowledge::{
    KnowledgePack, KnowledgeSource, ManifestLibrary, RepositoryInventory, detect_knowledge_gap,
};
use factory_native::lead::RiskClass;
use factory_native::output_contracts::{
    self, AGENT_OUTPUT_INVALID, CombinedReviewReceipt, OutputContractError, ReviewRouteEvidence,
    SkillCompatibility, SkillContentSections, SkillProposal, SkillSourceRef,
};
use factory_native::planning::route::{
    ReviewFloorInput, deterministic_review_floor, validate_planner_review_plan,
};
use factory_native::planning::{
    PlanningLane, ReviewPlan, ReviewPlanError, ReviewPlanSpecialization, ReviewerPlan, ReviewerRole,
};
use factory_native::portable_config::{
    AgentRouteConfig, AgentRoutesConfig, ConfigError, PortableConfig,
};
use factory_native::quality::ReceiptResult;
use factory_native::review::{FindingCategory, FindingSeverity};
use factory_native::skill_registry::{
    KnowledgeResolutionContext, PersistedKnowledgePack, ProjectLicensePolicy, SkillGapReason,
    SkillGapResolutionPlan, SkillPolicyRevision, SkillRegistryError, SkillRequirement,
    SkillResolver, SkillRevisionSource, SkillScope, SkillStatus, SkillValidationFacts,
    plan_skill_gap_resolution, resolve_skill, validate_skill_proposal,
};
use serde_json::{Value, json};
use sqlx_sqlite::{SqliteConnectOptions, SqlitePoolOptions};

fn temp_root(label: &str) -> PathBuf {
    let root = std::env::temp_dir().join(format!(
        "factory-cutover-{label}-{}-{}",
        std::process::id(),
        uuid::Uuid::new_v4()
    ));
    std::fs::create_dir_all(&root).unwrap();
    root
}

fn example_portable_config() -> PortableConfig {
    let raw = std::fs::read_to_string(
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../factory.example.json"),
    )
    .expect("factory.example.json");
    PortableConfig::import_json(&raw).expect("example config is canonical")
}

fn consent_facts(project_id: &str) -> SkillValidationFacts {
    SkillValidationFacts {
        project_id: Some(project_id.into()),
        request_id: None,
        languages: vec!["rust".into()],
        frameworks: Vec::new(),
        versions: Vec::new(),
        catalog_capabilities: vec!["chrono-timezones".into()],
        pinned_libraries: Vec::new(),
    }
}

fn library_inventory(pinned: Option<&str>) -> RepositoryInventory {
    let mut libraries = Vec::new();
    if let Some(version) = pinned {
        libraries.push(ManifestLibrary {
            name: "chrono".into(),
            version: Some(version.into()),
            manifest: "Cargo.toml".into(),
            ..Default::default()
        });
    }
    RepositoryInventory {
        manifests: vec!["Cargo.toml".into()],
        libraries,
        evidence_refs: vec!["Cargo.toml".into()],
        ..Default::default()
    }
}

fn knowledge_pack(library: &str, query: &str) -> KnowledgePack {
    KnowledgePack {
        library: library.into(),
        library_id: format!("{library}-docs"),
        query: query.into(),
        sources: vec![KnowledgeSource {
            title: format!("{library} official documentation"),
            url: format!("https://docs.rs/{library}/latest/{library}/"),
            kind: "official_documentation".into(),
            snippet: "Use DateTime<Utc> for timezone-aware timestamps.".into(),
            reputation: Some("official".into()),
            benchmark_score: None,
        }],
        pack_sha256: String::new(),
        fetched_at: "2026-12-23T00:00:00Z".into(),
    }
    .seal()
}

fn skill_proposal(pack: &KnowledgePack, now: &str, review_after: &str) -> SkillProposal {
    let source = &pack.sources[0];
    let mut proposal = SkillProposal {
        schema: output_contracts::SCHEMA_SKILL_PROPOSAL.into(),
        skill_id: "chrono-timezones".into(),
        name: "Chrono timezone-aware timestamps".into(),
        description: "Advisory guidance for timezone-aware timestamps with chrono.".into(),
        capability: "chrono-timezones".into(),
        compatibility: SkillCompatibility {
            languages: vec!["rust".into()],
            frameworks: Vec::new(),
            versions: Vec::new(),
        },
        sections: SkillContentSections {
            purpose: "Use timezone-aware chrono types instead of UTC-naive arithmetic.".into(),
            best_practices: vec!["Convert to DateTime<Utc> at the boundary.".into()],
            anti_patterns: vec!["Do not compare naive local times without a timezone.".into()],
            security_notes: vec!["Reject unbounded timezone database lookups.".into()],
            deprecations: Vec::new(),
            verification: vec!["Run cargo test for timezone boundary cases.".into()],
        },
        source_refs: vec![SkillSourceRef {
            source_ref: source.source_ref(),
            sha256: source.content_sha256(),
        }],
        provenance:
            factory_native::agent_runtime::discovery::KnowledgeProvenance::OfficialDocumentation,
        license: "MIT OR Apache-2.0".into(),
        review_after: review_after.into(),
        content_sha256: String::new(),
        supersedes_revision_id: None,
    };
    proposal.content_sha256 = proposal.canonical_content_sha256();
    let _ = now;
    proposal
}

fn skill_policy() -> SkillPolicyRevision {
    let mut policy = SkillPolicyRevision::default_v1();
    policy.allowed_licenses = vec!["MIT OR Apache-2.0".into()];
    policy.seal();
    policy.validate().unwrap();
    policy
}

fn review_plan(specializations: &[ReviewerSpecialization], mode: ReviewMode) -> ReviewPlan {
    ReviewPlan {
        required_specializations: specializations
            .iter()
            .map(|specialization| ReviewPlanSpecialization {
                specialization: *specialization,
                rationale: format!(
                    "{} is required for the frozen change scope and evidence.",
                    specialization.as_str()
                ),
                evidence_refs: vec![format!("spec:{}", specialization.as_str())],
            })
            .collect(),
        requested_mode: mode,
    }
}

fn reviewer_plan(roles: &[ReviewerRole]) -> ReviewerPlan {
    ReviewerPlan {
        roles: roles.to_vec(),
        required: roles.to_vec(),
        independent_principals: true,
    }
}

fn review_receipt(
    role: ReviewerRole,
    session: &str,
    principal: &str,
    candidate_sha: &str,
) -> ReviewReceipt {
    let contract = output_contracts::contract("reviewer", "review").unwrap();
    ReviewReceipt {
        schema: factory_native::agent_runtime::review_fleet::REVIEW_RECEIPT_SCHEMA.into(),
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

fn combined_review_receipt(
    specializations: Vec<ReviewerRole>,
    principal: &str,
    candidate_sha: &str,
) -> CombinedReviewReceipt {
    let contract = output_contracts::contract("reviewer", "combined-review").unwrap();
    CombinedReviewReceipt {
        schema: output_contracts::SCHEMA_COMBINED_REVIEW_RECEIPT.into(),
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
fn assets_and_contract_registry_cover_the_same_sixteen_actions_with_fail_closed_outputs() {
    assert_contract().expect("code-owned assets satisfy the cutover contract");
    let mut asset_actions = BTreeSet::new();
    for spec in ACTION_SPECS {
        assert!(
            asset_actions.insert((spec.role, spec.action, spec.output_schema)),
            "duplicate asset action {}/{}",
            spec.role,
            spec.action
        );
        let contract = output_contracts::contract(spec.role, spec.action)
            .unwrap_or_else(|| panic!("missing contract for {}/{}", spec.role, spec.action));
        assert_eq!(contract.schema_id, spec.output_schema);
        assert_eq!(contract.role, spec.role);
        assert_eq!(contract.action, spec.action);
        let legacy =
            output_contracts::decode_output(spec.role, spec.action, br#"{"unexpected":true}"#)
                .expect_err("unknown field must fail closed");
        assert_eq!(legacy.code(), AGENT_OUTPUT_INVALID);
        assert!(matches!(legacy, OutputContractError::Schema { .. }));
        let empty = output_contracts::decode_output(spec.role, spec.action, b"")
            .expect_err("empty output must fail closed");
        assert_eq!(empty.code(), AGENT_OUTPUT_INVALID);
    }
    assert_eq!(asset_actions.len(), 16);
    assert_eq!(output_contracts::contracts().len(), 16);
    let registry_actions: BTreeSet<_> = output_contracts::contracts()
        .iter()
        .map(|contract| (contract.role, contract.action, contract.schema_id))
        .collect();
    assert_eq!(asset_actions, registry_actions);
    // Removed role/actions cannot resolve even with a valid-looking pair.
    for (role, action) in [
        ("semantic_reviewer", "review"),
        ("reviewer_security", "review"),
        ("supervisor", "supervise"),
        ("reviewer", "combined-review-extra"),
    ] {
        assert!(output_contracts::contract(role, action).is_none());
        assert_eq!(
            output_contracts::decode_output(role, action, b"{}")
                .unwrap_err()
                .code(),
            AGENT_OUTPUT_INVALID
        );
    }
    // The change-set contract is shared by implementer/implement and
    // repairer/repair with one generated schema digest.
    let implement = output_contracts::contract("implementer", "implement").unwrap();
    let repair = output_contracts::contract("repairer", "repair").unwrap();
    assert_eq!(implement.schema_sha256, repair.schema_sha256);
    assert_eq!(implement.schema_id, output_contracts::SCHEMA_CHANGE_SET);
}

#[test]
fn explicit_inputs_and_outputs_never_persist_invalid_skill_proposals() {
    let root = temp_root("invalid-proposal");
    let path = root.join("factory.sqlite");
    let now = "2026-12-23T00:00:00Z";
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let pack = knowledge_pack("chrono", "timezone-aware timestamps");
    let policy = skill_policy();
    let license_policy = ProjectLicensePolicy::allow_only(&["MIT OR Apache-2.0"]);
    let persisted = [PersistedKnowledgePack::from_knowledge_pack(&pack)];
    let facts = consent_facts("project-1");
    let valid = skill_proposal(&pack, now, "2027-01-01T00:00:00Z");

    runtime.block_on(async {
        let db = Database::open(&path).await.unwrap();
        assert!(db.skill_revisions(None).await.unwrap().is_empty());
        // Invalid structured output and invalid proposals fail closed before
        // any revision row exists; the store remains empty.
        let error = output_contracts::decode_output(
            "librarian",
            "skill-author",
            serde_json::to_vec(&valid).unwrap().as_slice(),
        );
        // The raw proposal is valid; tampering a single digest must fail.
        assert!(error.is_ok());
        let mut wrong_hash = valid.clone();
        wrong_hash.content_sha256 = "0".repeat(64);
        assert!(matches!(
            validate_skill_proposal(
                &wrong_hash,
                &policy,
                &persisted,
                &license_policy,
                &facts,
                now
            )
            .unwrap_err(),
            SkillRegistryError::ProposalInvalid(_)
        ));
        assert!(db.skill_revisions(None).await.unwrap().is_empty());
        db.close().await;
    });

    for (label, mutate, expected_code) in [
        (
            "license",
            Box::new(|proposal: &mut SkillProposal| {
                proposal.license = "GPL-3.0-only".into();
                proposal.content_sha256 = proposal.canonical_content_sha256();
            }) as Box<dyn Fn(&mut SkillProposal)>,
            "SKILL_LICENSE_DENIED",
        ),
        (
            "source",
            Box::new(|proposal: &mut SkillProposal| {
                proposal.source_refs[0].sha256 = "d".repeat(64);
                proposal.content_sha256 = proposal.canonical_content_sha256();
            }),
            "SKILL_SOURCE_MISMATCH",
        ),
        (
            "secret",
            Box::new(|proposal: &mut SkillProposal| {
                proposal.sections.best_practices =
                    vec!["Use token ghp_0123456789abcdefghijklmnopqrstuvwx".into()];
                proposal.content_sha256 = proposal.canonical_content_sha256();
            }),
            "SKILL_PROPOSAL_INVALID",
        ),
        (
            "stale",
            Box::new(|proposal: &mut SkillProposal| {
                proposal.review_after = "2020-01-01T00:00:00Z".into();
                proposal.content_sha256 = proposal.canonical_content_sha256();
            }),
            "SKILL_STALE",
        ),
    ] {
        let mut proposal = valid.clone();
        mutate(&mut proposal);
        let error =
            validate_skill_proposal(&proposal, &policy, &persisted, &license_policy, &facts, now)
                .unwrap_err();
        assert_eq!(error.code(), expected_code, "{label}: {error}");
    }
}

#[tokio::test]
async fn knowledge_gap_to_skill_revision_resolver_and_frozen_bundle() {
    let now = "2026-12-23T00:00:00Z";
    let query = "timezone-aware timestamps with chrono";
    // A pinned library is not a KnowledgeGap, while an absent/unpinned library
    // is when the request objective or skill needs evidence it.
    assert!(
        detect_knowledge_gap(
            &library_inventory(Some("0.4.38")),
            "add chrono timezone support",
            &[],
            "chrono",
            query,
        )
        .is_err(),
        "a pinned library must not authorize unbounded external research"
    );
    assert!(
        detect_knowledge_gap(&library_inventory(None), "add export", &[], "chrono", query).is_err(),
        "an unevidenced library is not a KnowledgeGap"
    );
    let gap = detect_knowledge_gap(
        &library_inventory(None),
        "add chrono timezone support",
        &[],
        "chrono",
        query,
    )
    .expect("evidenced absent library is a KnowledgeGap");
    assert_eq!(gap.library, "chrono");
    assert!(gap.evidence_refs.contains(&"Cargo.toml".to_string()));

    let pack = knowledge_pack("chrono", query);
    assert!(pack.verify_sha256());
    let persisted = PersistedKnowledgePack::from_knowledge_pack(&pack);
    assert_eq!(persisted.library, "chrono");
    assert_eq!(persisted.sources.len(), 1);
    assert_eq!(
        persisted.sources[0].sha256,
        pack.sources[0].content_sha256()
    );
    let policy = skill_policy();
    let license_policy = ProjectLicensePolicy::allow_only(&["MIT OR Apache-2.0"]);
    let facts = consent_facts("project-1");
    let proposal = skill_proposal(&pack, now, "2027-01-01T00:00:00Z");
    let mut revision = validate_skill_proposal(
        &proposal,
        &policy,
        std::slice::from_ref(&persisted),
        &license_policy,
        &facts,
        now,
    )
    .expect("valid proposal creates a Candidate revision");
    assert_eq!(revision.status, SkillStatus::Candidate);
    assert_eq!(revision.scope, SkillScope::Run);
    // Bind the persisted candidate to the Project scope so it does not require
    // a synthetic intake request row outside this focused registry fixture.
    revision.scope = SkillScope::Project;
    revision.request_id = None;
    assert_eq!(revision.source_kind, SkillRevisionSource::Proposal);
    assert_eq!(revision.content_sha256, proposal.content_sha256);
    assert_eq!(revision.source_refs, proposal.source_refs);
    assert_eq!(revision.license, "MIT OR Apache-2.0");
    revision.verify_integrity().unwrap();

    // Persist through the real migration-backed database and prove the row is
    // immutable: UPDATE and DELETE are rejected by the database triggers.
    let root = temp_root("skill-lifecycle");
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
    sqlx::query::query(
        "INSERT INTO projects(id,repository,base_commit,created_at,identity)
         VALUES ('project-1','/tmp/repo',?1,?2,'')",
    )
    .bind("a".repeat(40))
    .bind(now)
    .execute(&pool)
    .await
    .unwrap();
    let saved = db.save_skill_revision(&revision).await.unwrap();
    assert_eq!(saved.revision_id, revision.revision_id);
    assert_eq!(
        db.skill_revisions(Some("project-1")).await.unwrap().len(),
        1
    );
    assert!(
        sqlx::query::query("UPDATE skill_revisions SET content='tampered' WHERE revision_id=?1")
            .bind(&saved.revision_id)
            .execute(&pool)
            .await
            .is_err(),
        "SkillRevision content must be immutable"
    );
    assert!(
        sqlx::query::query("DELETE FROM skill_revisions WHERE revision_id=?1")
            .bind(&saved.revision_id)
            .execute(&pool)
            .await
            .is_err(),
        "SkillRevision rows must be append-only"
    );
    // A Candidate is not usable; the deterministic resolver must emit a
    // SkillGap with an exact reason, including pinned lockfile libraries.
    let requirement = SkillRequirement {
        project_id: "project-1".into(),
        request_id: None,
        work_unit_id: Some("unit-1".into()),
        role: "implementer".into(),
        capability: "chrono-timezones".into(),
        library: Some("chrono".into()),
    };
    let pinned_facts = SkillValidationFacts {
        pinned_libraries: vec!["chrono".into()],
        ..facts.clone()
    };
    let unresolved = SkillResolver.resolve(
        &requirement,
        std::slice::from_ref(&saved),
        &pinned_facts,
        &license_policy,
        now,
    );
    assert!(unresolved.revision.is_none());
    let gap_record = unresolved.gap.expect("candidate revision is a SkillGap");
    assert_eq!(gap_record.reason, SkillGapReason::NoActiveRevision);
    assert_eq!(gap_record.pinned_libraries, vec!["chrono".to_string()]);
    assert_eq!(gap_record.capability, "chrono-timezones");

    // The SkillGap planner reuses the persisted pack for bounded skill-author.
    let plan = plan_skill_gap_resolution(
        &requirement,
        std::slice::from_ref(&saved),
        &facts,
        &license_policy,
        &policy,
        std::slice::from_ref(&persisted),
        None,
        now,
    );
    match plan {
        SkillGapResolutionPlan::AuthorFromKnowledgePack { skill_gap, task } => {
            assert_eq!(skill_gap.reason, SkillGapReason::NoActiveRevision);
            assert_eq!(task.role, "librarian");
            assert_eq!(task.action, "skill-author");
            assert_eq!(task.source_policy, "PERSISTED_KNOWLEDGE_PACK_ONLY");
            assert_eq!(
                task.knowledge_pack_sha256.as_deref(),
                Some(pack.pack_sha256.as_str())
            );
        }
        other => panic!("expected AuthorFromKnowledgePack, got {other:?}"),
    }
    // With no persisted pack the separate KnowledgeGap gate plans bounded
    // Librarian research followed by skill-author, and nothing when pinned.
    let research = plan_skill_gap_resolution(
        &requirement,
        &[],
        &facts,
        &license_policy,
        &policy,
        &[],
        Some(&KnowledgeResolutionContext {
            inventory: &library_inventory(None),
            objective: "add chrono timezone support",
            skill_needs: &[],
            query,
        }),
        now,
    );
    match research {
        SkillGapResolutionPlan::ResearchThenAuthor {
            knowledge_gap,
            research,
            author,
            ..
        } => {
            assert_eq!(knowledge_gap.library, "chrono");
            assert_eq!(research.action, "research");
            assert_eq!(author.action, "skill-author");
            assert_eq!(
                author.depends_on.as_deref(),
                Some("librarian:research:chrono-timezones")
            );
        }
        other => panic!("expected ResearchThenAuthor, got {other:?}"),
    }
    let pinned = plan_skill_gap_resolution(
        &requirement,
        &[],
        &pinned_facts,
        &license_policy,
        &policy,
        &[],
        Some(&KnowledgeResolutionContext {
            inventory: &library_inventory(Some("0.4.38")),
            objective: "add chrono timezone support",
            skill_needs: &[],
            query,
        }),
        now,
    );
    assert!(matches!(pinned, SkillGapResolutionPlan::Unresolved { .. }));

    // Review the licence and activate the immutable revision; the resolver
    // selects it deterministically.
    let reviewed = db
        .review_skill_license(&saved.revision_id, "trust-gate", "MIT OR Apache-2.0")
        .await
        .unwrap();
    assert!(reviewed.license_reviewed());
    let active = db
        .activate_skill_revision(&saved.revision_id, "core")
        .await
        .unwrap();
    assert_eq!(active.status, SkillStatus::Active);
    let resolved = resolve_skill(
        &requirement,
        std::slice::from_ref(&active),
        &facts,
        &license_policy,
        now,
    );
    let selected = resolved
        .revision
        .expect("active, licensed, fresh revision resolves");
    assert_eq!(selected.revision_id, saved.revision_id);

    // The resolved immutable revision feeds the implementer/worker frozen
    // bundle as untrusted advisory context, with exact revision/hash evidence.
    let contract = output_contracts::contract("implementer", "implement").unwrap();
    let bundle = compose_bundle(
        "implementer",
        "implement",
        &BundleOptions {
            repo_operations: false,
            reviewer_specialization: None,
            domain_skills: vec![selected.domain_skill_input()],
            context_json: r#"{"objective":"add chrono timezone support"}"#.into(),
            schema_id: contract.schema_id.into(),
            schema_json: contract.schema_text().unwrap(),
            schema_sha256: contract.schema_sha256.clone(),
        },
    )
    .expect("implementer bundle composes with domain skill revision");
    bundle.verify_frozen().unwrap();
    assert_eq!(bundle.schema_id, output_contracts::SCHEMA_CHANGE_SET);
    assert_eq!(bundle.schema_sha256, contract.schema_sha256);
    assert!(bundle.skill_revisions.iter().any(|skill| {
        skill.skill_id == selected.skill_id
            && skill.revision_id == selected.revision_id
            && skill.content_sha256 == selected.content_sha256
    }));
    assert!(bundle.system_prompt.contains(&selected.content));
    assert!(bundle.component_hashes.contains_key("output_schema"));
    assert_eq!(
        bundle.component_hashes["output_schema"],
        contract.schema_sha256
    );

    // A reviewer bundle carries the single reviewer role plus the requested
    // specialization skill and never a separate reviewer role identity.
    let reviewer_contract = output_contracts::contract("reviewer", "review").unwrap();
    let reviewer_bundle = compose_bundle(
        "reviewer",
        "review",
        &BundleOptions {
            repo_operations: false,
            reviewer_specialization: Some("security".into()),
            domain_skills: Vec::new(),
            context_json: "{}".into(),
            schema_id: reviewer_contract.schema_id.into(),
            schema_json: reviewer_contract.schema_text().unwrap(),
            schema_sha256: reviewer_contract.schema_sha256.clone(),
        },
    )
    .unwrap();
    reviewer_bundle.verify_frozen().unwrap();
    assert_eq!(reviewer_bundle.role, "reviewer");
    assert_eq!(
        reviewer_bundle.schema_id,
        output_contracts::SCHEMA_REVIEW_RECEIPT
    );

    db.close().await;
    pool.close().await;
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn review_floor_plan_and_gate_single_reviewer_modes_and_overrides() {
    // Direct STANDARD R0 is the weakest lane: COMBINED is allowed and the
    // deterministic floor contains Functional + CodeQuality.
    let low = ReviewFloorInput::new(PlanningLane::Direct, Assurance::Standard, RiskClass::R0);
    let low_floor = deterministic_review_floor(&low);
    assert_eq!(low_floor.minimum_mode, ReviewMode::Combined);
    assert_eq!(
        low_floor.required_specializations,
        vec![
            ReviewerSpecialization::Functional,
            ReviewerSpecialization::CodeQuality
        ]
    );

    // Elevated/CRITICAL/FORMAL_SPEC/security/schema/public-contract harden the
    // floor to INDEPENDENT and add the matching mandatory specializations.
    let elevated = ReviewFloorInput::new(PlanningLane::Direct, Assurance::Elevated, RiskClass::R0);
    let elevated_floor = deterministic_review_floor(&elevated);
    assert_eq!(elevated_floor.minimum_mode, ReviewMode::Independent);
    assert!(
        elevated_floor
            .required_specializations
            .contains(&ReviewerSpecialization::Operability)
    );

    let formal =
        ReviewFloorInput::new(PlanningLane::FormalSpec, Assurance::Standard, RiskClass::R1);
    let formal_floor = deterministic_review_floor(&formal);
    assert_eq!(formal_floor.minimum_mode, ReviewMode::Independent);
    assert!(
        formal_floor
            .required_specializations
            .contains(&ReviewerSpecialization::Architecture)
    );
    assert!(
        formal_floor
            .required_specializations
            .contains(&ReviewerSpecialization::Security)
    );

    let mut security_input =
        ReviewFloorInput::new(PlanningLane::Direct, Assurance::Standard, RiskClass::R0);
    security_input.check_tags = vec!["security".into()];
    let security_floor = deterministic_review_floor(&security_input);
    assert_eq!(security_floor.minimum_mode, ReviewMode::Independent);
    assert!(
        security_floor
            .required_specializations
            .contains(&ReviewerSpecialization::Security)
    );

    let mut public_input =
        ReviewFloorInput::new(PlanningLane::Direct, Assurance::Standard, RiskClass::R0);
    public_input.public_contract = true;
    let public_floor = deterministic_review_floor(&public_input);
    assert_eq!(public_floor.minimum_mode, ReviewMode::Independent);
    assert!(
        public_floor
            .required_specializations
            .contains(&ReviewerSpecialization::Testing)
    );

    // A project policy can only harden the deterministic floor.
    let mut harden_input =
        ReviewFloorInput::new(PlanningLane::Direct, Assurance::Standard, RiskClass::R0);
    harden_input.project_policy = ReviewPolicy {
        minimum_mode: ReviewMode::Independent,
        required_specializations: vec![ReviewerSpecialization::Security],
    };
    let hardened = deterministic_review_floor(&harden_input);
    assert_eq!(hardened.minimum_mode, ReviewMode::Independent);
    assert!(
        hardened
            .required_specializations
            .contains(&ReviewerSpecialization::Security)
    );

    // Planner omission and under-requested mode fail closed with exact codes.
    let incomplete = review_plan(&[ReviewerSpecialization::Functional], ReviewMode::Combined);
    let error = validate_planner_review_plan(&incomplete, &low).unwrap_err();
    assert_eq!(error.code(), "REVIEW_PLAN_INCOMPLETE");
    assert!(matches!(error, ReviewPlanError::Incomplete(_)));

    let low_mode = review_plan(
        &[
            ReviewerSpecialization::Functional,
            ReviewerSpecialization::CodeQuality,
        ],
        ReviewMode::Combined,
    );
    validate_planner_review_plan(&low_mode, &low).unwrap();
    let error = validate_planner_review_plan(
        &review_plan(&formal_floor.required_specializations, ReviewMode::Combined),
        &formal,
    )
    .unwrap_err();
    assert_eq!(error.code(), "REVIEW_MODE_INSUFFICIENT");
    assert!(matches!(error, ReviewPlanError::ModeInsufficient(_)));

    // Gate: COMBINED is admissible only below an INDEPENDENT floor.
    let low_roles = [ReviewerRole::Functional, ReviewerRole::CodeQuality];
    let low_plan = reviewer_plan(&low_roles);
    let candidate_sha = "a".repeat(40);
    let combined = combined_review_receipt(
        low_roles.to_vec(),
        "reviewer-session-principal",
        &candidate_sha,
    );
    let (mode, independent) = validate_review_gate_receipts(
        &low_floor,
        &low_plan,
        &[],
        Some(&combined),
        "implementer-principal",
    )
    .unwrap();
    assert_eq!(mode, ReviewMode::Combined);
    assert!(!independent);

    let formal_roles = formal_floor_roles(&formal_floor);
    let formal_plan = reviewer_plan(&formal_roles);
    let combined_error = validate_review_gate_receipts(
        &formal_floor,
        &formal_plan,
        &[],
        Some(&combined_review_receipt(
            formal_roles.clone(),
            "reviewer-session-principal",
            &candidate_sha,
        )),
        "implementer-principal",
    )
    .unwrap_err();
    assert_eq!(combined_error.code(), "REVIEWER_INDEPENDENCE_REQUIRED");
    let mut receipts = Vec::new();
    for (index, role) in formal_roles.iter().enumerate() {
        receipts.push(review_receipt(
            *role,
            &format!("reviewer-session-{index}"),
            &format!("reviewer-principal-{index}"),
            &candidate_sha,
        ));
    }
    let (mode, independent) = validate_review_gate_receipts(
        &formal_floor,
        &formal_plan,
        &receipts,
        None,
        "implementer-principal",
    )
    .unwrap();
    assert_eq!(mode, ReviewMode::Independent);
    assert!(independent);

    // Duplicate principal or the implementer acting as reviewer is rejected.
    let mut duplicate_principal = receipts.clone();
    duplicate_principal[1].reviewer_principal_id =
        duplicate_principal[0].reviewer_principal_id.clone();
    assert_eq!(
        validate_review_gate_receipts(
            &formal_floor,
            &formal_plan,
            &duplicate_principal,
            None,
            "implementer-principal",
        )
        .unwrap_err()
        .code(),
        "REVIEWER_INDEPENDENCE_REQUIRED"
    );
    let mut self_review = receipts.clone();
    self_review[0].reviewer_principal_id = "implementer-principal".into();
    assert_eq!(
        validate_review_gate_receipts(
            &formal_floor,
            &formal_plan,
            &self_review,
            None,
            "implementer-principal",
        )
        .unwrap_err()
        .code(),
        "REVIEWER_INDEPENDENCE_REQUIRED"
    );
    // Missing a required specialization is rejected before acceptance.
    assert_eq!(
        validate_review_gate_receipts(
            &formal_floor,
            &formal_plan,
            &receipts[..receipts.len() - 1],
            None,
            "implementer-principal",
        )
        .unwrap_err()
        .code(),
        "REVIEW_PLAN_INCOMPLETE"
    );
    // One receipt can never be reused for two specializations.
    let mut duplicate_role = receipts.clone();
    duplicate_role[1].reviewer_role = duplicate_role[0].reviewer_role;
    duplicate_role[1].receipt_id = "receipt-duplicate".into();
    assert_eq!(
        validate_review_gate_receipts(
            &formal_floor,
            &formal_plan,
            &duplicate_role,
            None,
            "implementer-principal",
        )
        .unwrap_err()
        .code(),
        "REVIEW_RECEIPT_INVALID"
    );
}

fn formal_floor_roles(floor: &ReviewPolicy) -> Vec<ReviewerRole> {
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

#[tokio::test]
async fn portable_config_roundtrip_reviewer_overrides_and_migrations_0123_0124() {
    // Portable config round-trips the canonical policy-only shape.
    let config = example_portable_config();
    let exported = config.export_json().unwrap();
    let imported = PortableConfig::import_json(&exported).unwrap();
    assert_eq!(exported, imported.export_json().unwrap());
    assert_eq!(
        imported.agents.routes.route("lead").unwrap().provider,
        "example-openai-compatible"
    );
    assert!(imported.agents.routes.route("triage").is_some());
    assert!(imported.agents.routes.route("operation_manager").is_some());
    let security = imported
        .agents
        .routes
        .reviewer_route_for(ReviewerSpecialization::Security)
        .unwrap();
    assert_eq!(security.provider, "codex");
    assert_eq!(security.model, "gpt-6-luna");
    let inherited = imported
        .agents
        .routes
        .reviewer_route_for(ReviewerSpecialization::Functional)
        .unwrap();
    let base_reviewer = imported.agents.routes.reviewer.as_ref().unwrap();
    assert_eq!(inherited.provider, base_reviewer.provider);
    assert_eq!(inherited.model, base_reviewer.model);
    let value: Value = serde_json::to_value(&imported).unwrap();
    for profile in value["executionProfiles"].as_array().unwrap() {
        assert!(profile.get("roles").is_none());
        assert!(profile.get("semanticReviewer").is_none());
        assert!(profile.get("reviewPolicy").is_some());
    }
    assert!(value["supervisorPolicy"].get("enabled").is_none());

    // Unknown legacy fields are rejected, not silently ignored.
    let base: Value = serde_json::from_str(&exported).unwrap();
    for legacy in [
        ("profile roles", {
            let mut bad = base.clone();
            bad["executionProfiles"][0]["roles"] = json!({"lead": {"provider": "p", "model": "m"}});
            bad
        }),
        ("profile semanticReviewer", {
            let mut bad = base.clone();
            bad["executionProfiles"][0]["semanticReviewer"] =
                json!({"provider": "p", "model": "m"});
            bad
        }),
        ("supervisor enabled", {
            let mut bad = base.clone();
            bad["supervisorPolicy"]["enabled"] = json!(true);
            bad
        }),
        ("reviewer_* route", {
            let mut bad = base.clone();
            bad["agents"]["routes"]["reviewer_security"] =
                json!({"provider": "codex", "model": "gpt-6-luna"});
            bad
        }),
    ] {
        let (label, bad) = legacy;
        let error: ConfigError = PortableConfig::import_json(&bad.to_string()).unwrap_err();
        assert_eq!(error.code(), "CONFIG_UNKNOWN_FIELD", "{label}: {error}");
    }
    // Missing mandatory routes fail closed with stable codes.
    let mut no_lead = base.clone();
    no_lead["agents"]["routes"]
        .as_object_mut()
        .unwrap()
        .remove("lead");
    assert_eq!(
        PortableConfig::import_json(&no_lead.to_string())
            .unwrap_err()
            .code(),
        "LEAD_ROUTE_REQUIRED"
    );
    let mut no_manager = base.clone();
    no_manager["agents"]["routes"]
        .as_object_mut()
        .unwrap()
        .remove("operation_manager");
    assert_eq!(
        PortableConfig::import_json(&no_manager.to_string())
            .unwrap_err()
            .code(),
        "ROLE_ROUTE_MISSING"
    );

    // Env > config > defaults and specialization overrides are resolved by the
    // canonical route table; env overrides never create a legacy role.
    let defaults: AgentRoutesConfig =
        serde_json::from_value(base["agents"]["routes"].clone()).unwrap();
    let mut configured = defaults.clone();
    configured.triage = Some(AgentRouteConfig {
        provider: "example-openai-compatible".into(),
        model: "config-model".into(),
        thinking: AgentThinking::Low,
    });
    let mut env = BTreeMap::new();
    env.insert("FACTORY_AGENT_ROUTE_LEAD".into(), "codex/gpt-6-luna".into());
    env.insert(
        "FACTORY_REVIEWER_ROUTE_SECURITY".into(),
        "example-openai-compatible/security-model".into(),
    );
    let resolved = AgentRoutesConfig::resolve(&defaults, &configured, &env).unwrap();
    assert_eq!(resolved.route("lead").unwrap().provider, "codex");
    assert_eq!(resolved.route("triage").unwrap().model, "config-model");
    assert_eq!(
        resolved
            .reviewer_route_for(ReviewerSpecialization::Security)
            .unwrap()
            .model,
        "security-model"
    );
    // Fresh database: migrations 0123/0124 create ten canonical roles, no
    // legacy role vocabulary, no supervisor `enabled` column and the immutable
    // skill-registry tables.
    let fresh_root = temp_root("fresh-migrations");
    let fresh_path = fresh_root.join("factory.sqlite");
    let fresh = Database::open(&fresh_path).await.unwrap();
    let roles = fresh.agent_role_views().await.unwrap();
    assert_eq!(roles.len(), 10);
    let role_names: BTreeSet<String> = roles.iter().map(|view| view.role.clone()).collect();
    let expected: BTreeSet<String> = factory_native::agent_roles::SEEDED_ROLES
        .iter()
        .map(|role| (*role).to_string())
        .collect();
    assert_eq!(role_names, expected);
    for legacy in [
        "semantic_reviewer",
        "reviewer_functional",
        "reviewer_architecture",
        "reviewer_code_quality",
        "reviewer_security",
        "reviewer_testing",
        "reviewer_operability",
        "supervisor",
    ] {
        assert!(
            !role_names.contains(legacy),
            "legacy role survived: {legacy}"
        );
    }
    let supervisor_json =
        serde_json::to_value(fresh.agent_supervisor_policy_view().await.unwrap()).unwrap();
    assert!(supervisor_json["effectivePolicy"].get("enabled").is_none());
    assert!(supervisor_json["effectivePolicy"].get("triggers").is_some());
    // Reviewer specialization override is stored as explicit data, not a role.
    let override_record = fresh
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
    assert_eq!(
        override_record.specialization,
        ReviewerSpecialization::Security
    );
    assert_eq!(override_record.thinking, AgentThinking::High);
    let overrides = fresh.agent_reviewer_route_overrides().await.unwrap();
    assert_eq!(overrides.len(), 1);
    assert_eq!(
        overrides[&ReviewerSpecialization::Security].model,
        "gpt-6-luna"
    );
    assert!(
        fresh
            .clear_agent_reviewer_route_override(
                ReviewerSpecialization::Security,
                Some(1),
                "owner",
            )
            .await
            .unwrap()
    );
    assert!(
        fresh
            .agent_reviewer_route_overrides()
            .await
            .unwrap()
            .is_empty()
    );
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
    for version in [123_i64, 124_i64, 125_i64, 126_i64, 127_i64, 128_i64] {
        let applied: i64 = sqlx::query_scalar::query_scalar(
            "SELECT COUNT(*) FROM _sqlx_migrations WHERE version=?1 AND success=1",
        )
        .bind(version)
        .fetch_one(&pool)
        .await
        .unwrap();
        assert_eq!(applied, 1, "migration {version} must be applied");
    }
    for (table, column) in [
        ("execution_profiles", "archived"),
        ("plan_reviews", "sequence"),
        ("model_call_reservations", "legacy_role"),
        ("agent_reviewer_route_override_revisions", "thinking"),
    ] {
        let exists: i64 = sqlx::query_scalar::query_scalar(
            "SELECT COUNT(*) FROM pragma_table_info(?1) WHERE name=?2",
        )
        .bind(table)
        .bind(column)
        .fetch_one(&pool)
        .await
        .unwrap();
        assert_eq!(exists, 1, "missing {table}.{column}");
    }
    let orphan: i64 = sqlx::query_scalar::query_scalar(
        "SELECT COUNT(*) FROM sqlite_master WHERE type='table' AND name='factory_settings'",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(
        orphan, 1,
        "factory_settings remains the runtime/access config store"
    );
    let semantic_columns: i64 = sqlx::query_scalar::query_scalar(
        "SELECT COUNT(*) FROM pragma_table_info('factory_settings') WHERE name LIKE 'semantic%'",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(
        semantic_columns, 0,
        "semantic review toggle column must be removed"
    );
    let verdict_guard: i64 = sqlx::query_scalar::query_scalar(
        "SELECT (SELECT COUNT(*) FROM sqlite_master WHERE type='index'
                  AND name='gate_decision_role_verdicts_verdict_idx')
              + (SELECT COUNT(*) FROM sqlite_master WHERE type='trigger'
                  AND name='gate_decision_role_verdicts_reviewer_only_insert')",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(verdict_guard, 2);
    let supervisor_columns: Vec<(String,)> = sqlx::query_as::query_as(
        "SELECT name FROM pragma_table_info('agent_supervisor_policy_revisions')",
    )
    .fetch_all(&pool)
    .await
    .unwrap();
    assert!(
        !supervisor_columns.iter().any(|(name,)| name == "enabled"),
        "supervisor policy has no enabled column"
    );
    for table in [
        "skill_revisions",
        "skill_policy_revisions",
        "skill_gaps",
        "knowledge_gaps",
    ] {
        let exists: i64 = sqlx::query_scalar::query_scalar(
            "SELECT COUNT(*) FROM sqlite_master WHERE type='table' AND name=?1",
        )
        .bind(table)
        .fetch_one(&pool)
        .await
        .unwrap();
        assert_eq!(exists, 1, "missing table {table}");
    }
    for dropped in ["agentic_skills", "skill_packs"] {
        let exists: i64 = sqlx::query_scalar::query_scalar(
            "SELECT COUNT(*) FROM sqlite_master WHERE type='table' AND name=?1",
        )
        .bind(dropped)
        .fetch_one(&pool)
        .await
        .unwrap();
        assert_eq!(exists, 0, "legacy table survived: {dropped}");
    }
    pool.close().await;
    let _ = std::fs::remove_dir_all(fresh_root);

    // Upgrade path: start from the 0122 schema with a legacy V2 profile that
    // carries `roles`/`semantic_reviewer`, then open through the embedded 0123
    // preflight/migration and 0124. Legacy role rows disappear and the profile
    // becomes canonical, revisioned and policy-only.
    let upgrade_root = temp_root("upgrade-0122");
    let migrations = copy_migrations_through(&upgrade_root, 122);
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
    let now = Utc::now().to_rfc3339();
    let legacy_content = json!({
        "name": "Legacy V2 Balanced",
        "description": "legacy profile with routes",
        "category": "BALANCED",
        "roles": {
            "lead": {"provider": "opencode-go", "model": "deepseek-v4.1-flash"},
            "implementer": {"provider": "opencode-go", "model": "deepseek-v4.1-flash"},
            "semanticReviewer": {"provider": "codex", "model": "gpt-6-luna"}
        },
        "operations": {
            "modelRequestTimeoutSecs": 300,
            "toolCallTimeoutSecs": 600,
            "maxRequestBytes": 2097152,
            "maxResponseBytes": 2097152,
            "maxGenerationTokens": 8192,
            "maxInFlightOperations": 4
        },
        "progress": {
            "diagnoseAfterStagnantCheckpoints": 2,
            "escalateAfterUnsuccessfulReplans": 1,
            "observationTimeoutSecs": 300
        },
        "autoStart": {"enabled": false, "riskClasses": []}
    })
    .to_string();
    sqlx::query::query("DROP TRIGGER agent_role_route_revisions_immutable_update")
        .execute(&legacy_pool)
        .await
        .unwrap();
    sqlx::query::query(
        "UPDATE agent_role_route_revisions
         SET enabled=1, provider='opencode-go', model='deepseek-v4.1-flash'
         WHERE role='semantic_reviewer' AND revision=1",
    )
    .execute(&legacy_pool)
    .await
    .unwrap();
    sqlx::query::query(
        "UPDATE agent_role_route_revisions
         SET enabled=1, provider='codex', model='gpt-6-luna'
         WHERE role='reviewer_security' AND revision=1",
    )
    .execute(&legacy_pool)
    .await
    .unwrap();
    sqlx::query::query(
        "INSERT INTO agent_principals(identity_id,role,principal_id,created_by,created_at)
         VALUES ('legacy-security-id','reviewer_security','legacy-security-principal','fixture',?1)",
    )
    .bind(&now)
    .execute(&legacy_pool)
    .await
    .unwrap();
    sqlx::query::query(
        "INSERT INTO agent_sessions
         (session_id,campaign_id,operation_id,role,identity_id,principal_id,
          role_definition_revision,route_revision,tool_pack,state,provider,model,
          created_at,updated_at)
         VALUES ('legacy-session','campaign-1','op-1','reviewer_security','legacy-security-id',
                 'legacy-security-principal',1,1,'REVIEW','ACTIVE','codex','gpt-6-luna',?1,?1)",
    )
    .bind(&now)
    .execute(&legacy_pool)
    .await
    .unwrap();
    sqlx::query::query(
        "INSERT INTO execution_profiles
         (id,current_revision,content_hash,created_at,updated_at)
         VALUES ('legacy-profile',1,'legacy-hash',?1,?1)",
    )
    .bind(&now)
    .execute(&legacy_pool)
    .await
    .unwrap();
    sqlx::query::query(
        "INSERT INTO execution_profile_revisions
         (revision_id,profile_id,revision,content_json,content_hash,actor,created_at,schema_version)
         VALUES ('legacy-revision','legacy-profile',1,?1,'legacy-hash','owner',?2,2)",
    )
    .bind(&legacy_content)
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
    let upgraded_roles = upgraded.agent_role_views().await.unwrap();
    assert_eq!(upgraded_roles.len(), 10);
    for legacy in [
        "semantic_reviewer",
        "reviewer_functional",
        "reviewer_architecture",
        "reviewer_code_quality",
        "reviewer_security",
        "reviewer_testing",
        "reviewer_operability",
        "supervisor",
    ] {
        assert!(
            !upgraded_roles.iter().any(|view| view.role == legacy),
            "legacy role survived upgrade: {legacy}"
        );
    }
    let reviewer = upgraded.agent_role_view("reviewer").await.unwrap();
    assert_eq!(reviewer.configured_route.provider, "opencode-go");
    let overrides = upgraded.agent_reviewer_route_overrides().await.unwrap();
    assert_eq!(
        overrides[&ReviewerSpecialization::Security].provider,
        "codex"
    );
    let profile = upgraded
        .execution_profile_revision("legacy-profile", "legacy-revision")
        .await
        .unwrap();
    assert_eq!(profile.schema_version, 3);
    assert_eq!(profile.content.name, "Legacy V2 Balanced");
    assert_eq!(profile.content.review_policy, ReviewPolicy::default());
    let profile_value = serde_json::to_value(&profile.content).unwrap();
    assert!(profile_value.get("roles").is_none());
    assert!(profile_value.get("semanticReviewer").is_none());
    assert!(profile_value.get("reviewPolicy").is_some());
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
    let migrated_session: (String, String, String) = sqlx::query_as::query_as(
        "SELECT role,reviewer_specialization,reviewer_mode
         FROM agent_sessions WHERE session_id='legacy-session'",
    )
    .fetch_one(&upgraded_pool)
    .await
    .unwrap();
    assert_eq!(
        migrated_session,
        (
            "reviewer".to_string(),
            "security".to_string(),
            "INDEPENDENT".to_string()
        )
    );
    upgraded_pool.close().await;
    let _ = std::fs::remove_dir_all(upgrade_root);
}

#[test]
fn repair_loop_and_operation_manager_trigger_are_deterministic_and_fail_closed() {
    // Repair authorization: canonical severity points only, independent
    // reviewer evidence, R2/R3 human stop, and bounded budgets.
    let finding = factory_native::review::ReviewFinding {
        id: "finding-1".into(),
        severity: FindingSeverity::Blocking,
        category: FindingCategory::Functional,
        message: "The required status value is wrong.".into(),
        points: FindingSeverity::Blocking.canonical_points(),
        rationale: "The exact diff returns the wrong status.".into(),
        evidence_refs: vec!["src/lib.rs:12".into()],
    };
    assert_eq!(
        score_findings(std::slice::from_ref(&finding))
            .unwrap()
            .total_points,
        5
    );
    let mut bad_points = finding.clone();
    bad_points.points = 99;
    assert!(score_findings(&[bad_points]).is_err());

    let policy = AutonomyPolicy {
        enabled: true,
        repair_point_budgets: [8, 5, 0, 0],
        repair_cycle_budgets: [2, 1, 0, 0],
    };
    policy.validate().unwrap();
    let authorize = authorize_repair(&RepairRequest {
        risk_class: "R0",
        policy: &policy,
        findings: std::slice::from_ref(&finding),
        reviewer_result: ReceiptResult::ChangesRequested,
        reviewer_evidence_executed: true,
        reviewer_principal: "reviewer-principal",
        implementer_principal: "implementer-principal",
        verifier_principal: "verifier-principal",
        prior_repair_cycles: 0,
    })
    .unwrap();
    assert_eq!(
        authorize,
        RepairDecision::Authorize {
            cycle: 1,
            points: 5
        }
    );

    // R2/R3 cannot be auto-repaired; the reviewer cannot be the implementer.
    let human = authorize_repair(&RepairRequest {
        risk_class: "R2",
        policy: &policy,
        findings: std::slice::from_ref(&finding),
        reviewer_result: ReceiptResult::ChangesRequested,
        reviewer_evidence_executed: true,
        reviewer_principal: "reviewer-principal",
        implementer_principal: "implementer-principal",
        verifier_principal: "verifier-principal",
        prior_repair_cycles: 0,
    })
    .unwrap();
    assert!(matches!(human, RepairDecision::HumanRequired { .. }));
    let self_review = authorize_repair(&RepairRequest {
        risk_class: "R0",
        policy: &policy,
        findings: std::slice::from_ref(&finding),
        reviewer_result: ReceiptResult::ChangesRequested,
        reviewer_evidence_executed: true,
        reviewer_principal: "implementer-principal",
        implementer_principal: "implementer-principal",
        verifier_principal: "verifier-principal",
        prior_repair_cycles: 0,
    })
    .unwrap();
    assert!(matches!(self_review, RepairDecision::Deny { .. }));
    let exhausted = authorize_repair(&RepairRequest {
        risk_class: "R0",
        policy: &policy,
        findings: std::slice::from_ref(&finding),
        reviewer_result: ReceiptResult::ChangesRequested,
        reviewer_evidence_executed: true,
        reviewer_principal: "reviewer-principal",
        implementer_principal: "implementer-principal",
        verifier_principal: "verifier-principal",
        prior_repair_cycles: 2,
    })
    .unwrap();
    assert!(matches!(exhausted, RepairDecision::Deny { .. }));

    // Operation Manager: policy-gated deterministic trigger and no-progress
    // breaker; model diagnosis cannot mutate state or clear the hard stop.
    let supervisor_policy = AgentSupervisorPolicy {
        triggers: AgentSupervisorTriggers {
            stage_transition: true,
            failed_attempts_threshold: Some(3),
            repair_threshold: Some(2),
            no_progress_percent: Some(80),
            no_progress_diagnose_after_checkpoints: 2,
            reviewer_blocked: true,
            risk_change: true,
            budget_warning_percent: 80,
            spec_ambiguity: true,
            provider_failure_threshold: Some(3),
            owner_message: true,
        },
        max_interventions_per_campaign: 3,
        intervention_mode: SupervisorInterventionMode::ProposalOnly,
        cooldown_seconds: 300,
        escalate_to_owner: true,
    };
    supervisor_policy.validate().unwrap();
    let mut event = SupervisorEvent::new(SupervisionTrigger::NoProgress);
    event.campaign_id = "campaign-1".into();
    event.operation_id = "operation-1".into();
    event.supervisor_session_id = "supervisor-session-1".into();
    event.no_progress_percent = 79;
    event.stagnant_checkpoints = 1;
    event.dedupe_key = "no-progress:1".into();
    assert!(!trigger_fires(&supervisor_policy, &event));
    event.no_progress_percent = 80;
    assert!(trigger_fires(&supervisor_policy, &event));
    event.no_progress_percent = 0;
    event.stagnant_checkpoints = 2;
    assert!(trigger_fires(&supervisor_policy, &event));
    assert_eq!(
        no_progress_state(NoProgressSnapshot {
            stagnant_checkpoints: 2,
            unsuccessful_replans: 0,
            diagnose_after_stagnant_checkpoints: 2,
            escalate_after_unsuccessful_replans: 1,
        }),
        NoProgressState::Diagnose
    );
    assert_eq!(
        no_progress_state(NoProgressSnapshot {
            stagnant_checkpoints: 2,
            unsuccessful_replans: 1,
            diagnose_after_stagnant_checkpoints: 2,
            escalate_after_unsuccessful_replans: 1,
        }),
        NoProgressState::OwnerEscalation
    );
    let evidence = SupervisionEvidence {
        r#ref: "telemetry:1".into(),
        sha256: "d".repeat(64),
    };
    let output = SupervisorModelOutput {
        finding: SupervisionFinding {
            schema: "factory.supervision_finding.v1".into(),
            finding_id: "finding-1".into(),
            campaign_id: "campaign-1".into(),
            operation_id: "operation-1".into(),
            supervisor_session_id: "supervisor-session-1".into(),
            trigger: SupervisionTrigger::NoProgress,
            category: SupervisionCategory::Loop,
            severity: SupervisionSeverity::Warning,
            summary: "The campaign stalled for two checkpoints.".into(),
            evidence_refs: vec![evidence.clone()],
            observed_metrics: json!({"stagnantCheckpoints": 2}),
            hypothesis: "The repair loop repeats the same failed check.".into(),
            confidence: 80,
            proposed_intervention_id: None,
            created_at: "2026-12-23T00:00:00Z".into(),
        },
        proposal: None,
    };
    // Both output schema registry and supervisor admission accept the same
    // typed finding; missing evidence fails closed.
    output_contracts::decode_output(
        "operation_manager",
        "supervise",
        serde_json::to_vec(&output).unwrap().as_slice(),
    )
    .unwrap();
    let mut ledger = SupervisorLedger::new();
    let now = chrono::DateTime::parse_from_rfc3339("2026-12-23T00:00:00Z")
        .unwrap()
        .with_timezone(&Utc);
    admit_supervisor_output(&supervisor_policy, &event, &mut ledger, &output, now).unwrap();
    assert_eq!(
        ledger.interventions, 0,
        "read-only diagnose does not apply an intervention"
    );
    let mut invalid_output = output.clone();
    invalid_output.finding.evidence_refs.clear();
    assert!(
        admit_supervisor_output(
            &supervisor_policy,
            &event,
            &mut ledger,
            &invalid_output,
            now,
        )
        .is_err()
    );
}
