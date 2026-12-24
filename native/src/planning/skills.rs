//! Canonical technology skill requirements and freshness classification.
//!
//! `skill_revisions` is the single source of truth. The frozen legacy
//! `SkillPack` catalog is archived for historical evidence tests only and is
//! never consulted by active planning or refresh classification. A technology
//! is `Fresh` only when the latest immutable canonical revision is ACTIVE,
//! unexpired, within `review_after` and licence-reviewed. Planning never
//! installs or mutates a revision; missing or non-fresh canonical revisions
//! fail closed and refresh scheduling enqueues a bounded superseding request.

use serde::{Deserialize, Serialize};

use crate::agentic::StackProfile;
use crate::planning::{SkillPlan, SkillReviewBasis};
use crate::skill_registry::{SkillRevision, SkillStatus};

mod catalog;

pub use catalog::BUILTIN_TECHNOLOGIES;
#[cfg(test)]
pub use catalog::{
    BUILTIN_CATALOG_FROZEN_LEN, BUILTIN_CONTENT_REVIEWED_AT, BUILTIN_REVIEW_AFTER,
    BUILTIN_SOURCE_CHECKED_AT,
};

pub const SKILL_PACK_REVIEW_DAYS: i64 = 90;
pub const MAX_SKILL_PACK_STATUSES: usize = 256;

/// Effective freshness of a technology's canonical skill revision. Only
/// `Fresh` is usable by `FORMAL_SPEC` planning; every other state blocks.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum SkillPackState {
    /// A canonical APPROVED/ACTIVE revision is fresh, licensed and reviewed.
    Fresh,
    /// A persisted canonical revision exists but is not yet fresh/usable; a
    /// superseding bounded refresh request may be enqueued.
    Due,
    /// A persisted canonical revision is due/refreshable; refresh scheduling
    /// may enqueue a superseding revision request without mutating it.
    Refreshable,
    /// A persisted canonical revision failed validation or cannot be used.
    Stale,
    /// No canonical revision exists for this technology.
    Missing,
}

impl SkillPackState {
    pub const fn is_blocking(self) -> bool {
        !matches!(self, Self::Fresh)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SkillPackSummary {
    pub version: String,
    pub content_sha256: String,
    pub source_checked_at: String,
    pub content_reviewed_at: String,
    pub review_basis: SkillReviewBasis,
    pub review_after: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SkillPackStatus {
    pub technology: String,
    pub state: SkillPackState,
    pub blocking: bool,
    pub persisted: Option<SkillPackSummary>,
    pub builtin: Option<SkillPackSummary>,
    pub reason: String,
}

fn revision_matches_technology(revision: &SkillRevision, technology: &str) -> bool {
    revision.skill_id.eq_ignore_ascii_case(technology)
        || revision.capability.eq_ignore_ascii_case(technology)
}

fn revision_summary(revision: &SkillRevision) -> SkillPackSummary {
    SkillPackSummary {
        version: revision.capability.clone(),
        content_sha256: revision.content_sha256.clone(),
        source_checked_at: revision.created_at.clone(),
        content_reviewed_at: revision.license_reviewed_at.clone().unwrap_or_default(),
        review_basis: if revision.license_reviewed() {
            SkillReviewBasis::ContentReviewed
        } else {
            SkillReviewBasis::SourceAvailabilityOnly
        },
        review_after: revision.review_after.clone(),
    }
}

/// Classify one required technology strictly from canonical immutable
/// revisions. The archived builtin catalog never turns a missing revision into
/// a `Fresh` state.
pub fn classify_technology(
    technology: &str,
    revisions: &[SkillRevision],
    now: &str,
) -> SkillPackStatus {
    let mut matching: Vec<&SkillRevision> = revisions
        .iter()
        .filter(|revision| revision_matches_technology(revision, technology))
        .collect();
    matching.sort_by(|left, right| {
        left.created_at
            .cmp(&right.created_at)
            .then_with(|| left.revision_id.cmp(&right.revision_id))
    });
    let Some(revision) = matching.last().copied() else {
        return SkillPackStatus {
            technology: technology.to_string(),
            state: SkillPackState::Missing,
            blocking: true,
            persisted: None,
            builtin: None,
            reason: "no canonical skill revision exists for this technology".to_string(),
        };
    };

    let (state, reason) = if revision.verify_integrity().is_err() {
        (
            SkillPackState::Stale,
            "the latest canonical skill revision failed integrity verification".to_string(),
        )
    } else if revision.status == SkillStatus::Active
        && !revision.is_expired(now)
        && !revision.is_stale(now)
        && revision.license_reviewed()
    {
        (
            SkillPackState::Fresh,
            "the latest canonical revision is ACTIVE, fresh and licence-reviewed".to_string(),
        )
    } else if revision.status == SkillStatus::Revoked {
        (
            SkillPackState::Stale,
            "the latest canonical revision is REVOKED".to_string(),
        )
    } else if revision.status == SkillStatus::Expired || revision.is_expired(now) {
        (
            SkillPackState::Due,
            "the latest canonical revision is EXPIRED; a superseding revision is required"
                .to_string(),
        )
    } else if revision.status == SkillStatus::Candidate {
        (
            SkillPackState::Due,
            "the latest canonical revision is CANDIDATE and not active".to_string(),
        )
    } else if revision.is_stale(now) {
        (
            SkillPackState::Due,
            "the latest canonical revision is past review_after".to_string(),
        )
    } else {
        (
            SkillPackState::Stale,
            "the latest canonical revision is not active, fresh and licence-reviewed".to_string(),
        )
    };

    SkillPackStatus {
        technology: technology.to_string(),
        state,
        blocking: state.is_blocking(),
        persisted: Some(revision_summary(revision)),
        builtin: None,
        reason,
    }
}

/// Classify a bounded, de-duplicated technology list in deterministic order.
pub fn classify_skill_packs(
    technologies: &[String],
    revisions: &[SkillRevision],
    now: &str,
) -> Vec<SkillPackStatus> {
    technologies
        .iter()
        .take(MAX_SKILL_PACK_STATUSES)
        .map(|technology| classify_technology(technology, revisions, now))
        .collect()
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum SkillPlanError {
    #[error("skill revision is required for: {0}")]
    Missing(String),
    #[error("skill revision is stale for: {0}")]
    Stale(String),
    #[error("invalid skill plan: {0}")]
    Invalid(String),
}

/// Technologies evidenced by the detected stack. Names are normalized to lower
/// case and de-duplicated so the same technology cannot require two revisions.
pub fn required_technologies(stack: &StackProfile) -> Vec<String> {
    let mut technologies = Vec::new();
    for technology in stack
        .languages
        .iter()
        .chain(stack.frameworks.iter())
        .chain(stack.package_managers.iter())
        .chain(stack.build_tools.iter())
        .chain(stack.data.iter())
        .chain(stack.test_frameworks.iter())
        .chain(stack.browser.iter())
        .chain(stack.infra.iter())
    {
        let normalized = technology.trim().to_ascii_lowercase();
        if !normalized.is_empty() && !technologies.contains(&normalized) {
            technologies.push(normalized);
        }
    }
    technologies.sort();
    technologies
}

/// Build a canonical skill plan from persisted `skill_revisions`. Every
/// required technology must be covered by a `Fresh` canonical revision; the
/// archived legacy catalog is never proposed or installed. The plan lists only
/// existing canonical coverage and proposes no legacy packs.
pub fn build_skill_plan(
    stack: &StackProfile,
    revisions: &[SkillRevision],
    now: &str,
) -> Result<SkillPlan, SkillPlanError> {
    let needs = required_technologies(stack);
    let statuses = classify_skill_packs(&needs, revisions, now);
    let mut existing = Vec::new();
    for status in statuses {
        match status.state {
            SkillPackState::Fresh => existing.push(status.technology),
            SkillPackState::Missing => {
                return Err(SkillPlanError::Missing(status.technology));
            }
            SkillPackState::Due | SkillPackState::Refreshable | SkillPackState::Stale => {
                return Err(SkillPlanError::Stale(status.technology));
            }
        }
    }
    let plan = SkillPlan {
        needs,
        existing,
        proposed: Vec::new(),
        owner: "Librarian".into(),
    };
    plan.validate().map_err(SkillPlanError::Invalid)?;
    Ok(plan)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agent_runtime::discovery::KnowledgeProvenance;
    use crate::output_contracts::{
        SCHEMA_SKILL_PROPOSAL, SkillCompatibility, SkillContentSections, SkillProposal,
        SkillSourceRef,
    };
    use crate::skill_registry::{
        PersistedKnowledgePack, ProjectLicensePolicy, SkillPolicyRevision, validate_skill_proposal,
    };

    const NOW: &str = "2026-11-09T00:00:00Z";

    fn rust_stack() -> StackProfile {
        StackProfile {
            languages: vec!["rust".into()],
            package_managers: vec!["cargo".into()],
            build_tools: vec!["cargo".into()],
            ..StackProfile::default()
        }
    }

    fn pack() -> crate::knowledge::KnowledgePack {
        crate::knowledge::KnowledgePack {
            library: "chrono".into(),
            library_id: "/chronotope/chrono".into(),
            query: "timezone aware export".into(),
            sources: vec![crate::knowledge::KnowledgeSource {
                title: "Chrono docs".into(),
                url: "https://context7.com/chronotope/chrono".into(),
                kind: "CONTEXT7_MCP".into(),
                snippet: "Use Utc::now().to_rfc3339().".into(),
                reputation: None,
                benchmark_score: None,
            }],
            pack_sha256: String::new(),
            fetched_at: "2026-12-22T00:00:00Z".into(),
        }
        .seal()
    }

    fn proposal(pack: &crate::knowledge::KnowledgePack, skill_id: &str) -> SkillProposal {
        let source = &pack.sources[0];
        let mut proposal = SkillProposal {
            schema: SCHEMA_SKILL_PROPOSAL.into(),
            skill_id: skill_id.into(),
            name: format!("{skill_id} guidance"),
            description: "Advisory guidance derived from official documentation.".into(),
            capability: skill_id.into(),
            compatibility: SkillCompatibility {
                languages: vec!["rust".into()],
                frameworks: vec![],
                versions: vec![],
            },
            sections: SkillContentSections {
                purpose: "Use deterministic checks.".into(),
                best_practices: vec!["Verify against official docs.".into()],
                anti_patterns: vec![],
                security_notes: vec![],
                deprecations: vec![],
                verification: vec!["cargo test".into()],
            },
            source_refs: vec![SkillSourceRef {
                source_ref: source.source_ref(),
                sha256: source.content_sha256(),
            }],
            provenance: KnowledgeProvenance::OfficialDocumentation,
            license: "MIT".into(),
            review_after: "2027-01-20T00:00:00Z".into(),
            content_sha256: String::new(),
            supersedes_revision_id: None,
        };
        proposal.content_sha256 = proposal.canonical_content_sha256();
        proposal
    }

    fn active_revision(technology: &str, status: SkillStatus, review_after: &str) -> SkillRevision {
        let pack = pack();
        let mut policy = SkillPolicyRevision::default_v1();
        policy.allowed_licenses = vec!["MIT".into()];
        policy.seal();
        let facts = crate::skill_registry::SkillValidationFacts {
            project_id: Some("project-1".into()),
            request_id: Some("request-1".into()),
            languages: vec!["rust".into()],
            frameworks: vec![],
            versions: vec![],
            catalog_capabilities: vec![technology.into()],
            pinned_libraries: vec![],
        };
        let proposal = proposal(&pack, technology);
        let mut revision = validate_skill_proposal(
            &proposal,
            &policy,
            &[PersistedKnowledgePack::from_knowledge_pack(&pack)],
            &ProjectLicensePolicy::allow_only(&["MIT"]),
            &facts,
            "2026-10-01T00:00:00Z",
        )
        .unwrap();
        revision.review_after = review_after.into();
        revision.status = status;
        revision.license_reviewed_at = Some("2026-10-01T01:00:00Z".into());
        revision.license_reviewed_by = Some("owner".into());
        revision
    }

    #[test]
    fn builtin_catalog_never_makes_a_missing_revision_fresh() {
        for technology in ["rust", "cargo", "typescript"] {
            let status = classify_technology(technology, &[], NOW);
            assert_ne!(status.state, SkillPackState::Fresh, "{technology}");
            assert!(status.blocking);
            assert!(status.persisted.is_none());
            assert!(status.builtin.is_none());
        }
        let plan = build_skill_plan(&rust_stack(), &[], NOW);
        assert!(
            matches!(
                plan,
                Err(SkillPlanError::Missing(_) | SkillPlanError::Stale(_))
            ),
            "missing canonical revisions must fail closed, got {plan:?}"
        );
    }

    #[test]
    fn canonical_fresh_revision_is_required_for_planning() {
        let revisions = vec![
            active_revision("rust", SkillStatus::Active, "2027-01-01T00:00:00Z"),
            active_revision("cargo", SkillStatus::Active, "2027-01-01T00:00:00Z"),
        ];
        let status = classify_technology("rust", &revisions, NOW);
        assert_eq!(status.state, SkillPackState::Fresh);
        assert!(!status.blocking);
        assert!(status.persisted.is_some());
        let plan = build_skill_plan(&rust_stack(), &revisions, NOW).unwrap();
        assert!(plan.needs.contains(&"rust".into()));
        assert!(plan.existing.contains(&"rust".into()));
        assert!(plan.existing.contains(&"cargo".into()));
        assert!(
            plan.proposed.is_empty(),
            "planning never proposes archived legacy packs"
        );
        plan.validate().unwrap();
    }

    #[test]
    fn stale_or_candidate_revision_blocks_planning() {
        let stale = active_revision("rust", SkillStatus::Active, "2026-04-01T00:00:00Z");
        let status = classify_technology("rust", std::slice::from_ref(&stale), NOW);
        assert_ne!(status.state, SkillPackState::Fresh);
        assert!(status.blocking);
        let stack = StackProfile {
            languages: vec!["rust".into()],
            ..StackProfile::default()
        };
        assert!(matches!(
            build_skill_plan(&stack, &[stale], NOW),
            Err(SkillPlanError::Stale(_))
        ));

        let candidate = active_revision("rust", SkillStatus::Candidate, "2027-01-01T00:00:00Z");
        let status = classify_technology("rust", &[candidate], NOW);
        assert_ne!(status.state, SkillPackState::Fresh);
        assert!(status.blocking);
    }

    #[test]
    fn archived_legacy_catalog_is_frozen_only_in_tests() {
        assert_eq!(
            BUILTIN_TECHNOLOGIES.len(),
            BUILTIN_CATALOG_FROZEN_LEN,
            "the archived legacy catalog is frozen; author new skills through the canonical Skill Registry flow"
        );
    }

    #[test]
    fn catalog_is_bounded_source_cited_and_valid() {
        let mut seen = std::collections::BTreeSet::new();
        for technology in BUILTIN_TECHNOLOGIES {
            assert!(seen.insert(*technology), "duplicate catalog entry");
            let pack = super::catalog::builtin_skill_pack(technology)
                .unwrap_or_else(|| panic!("missing archived pack for {technology}"));
            pack.validate()
                .unwrap_or_else(|error| panic!("invalid archived pack for {technology}: {error}"));
            assert!(!pack.best_practices.is_empty());
            assert!(!pack.security_notes.is_empty());
            assert!(!pack.commands.is_empty());
            assert!(
                pack.source_urls
                    .iter()
                    .all(|url| url.starts_with("https://")),
                "pack for {technology} must cite HTTPS sources"
            );
        }
    }

    #[test]
    fn broad_detected_stack_is_fully_covered_by_the_archived_catalog() {
        let root =
            std::env::temp_dir().join(format!("factory-skill-catalog-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(root.join("migrations")).unwrap();
        std::fs::create_dir_all(root.join("k8s")).unwrap();
        std::fs::create_dir_all(root.join("terraform")).unwrap();
        std::fs::create_dir_all(root.join(".github/workflows")).unwrap();
        std::fs::write(
            root.join("Cargo.toml"),
            r#"[dependencies]
axum = "1"
actix-web = "4"
rocket = "0.5"
sqlx = "0.8"
serde = "1"
tracing = "0.1"
reqwest = "0.12"
hyper = "1"
tonic = "0.12"
diesel = "2"
tauri = "2"
"#,
        )
        .unwrap();
        std::fs::write(
            root.join("package.json"),
            r#"{"packageManager":"pnpm@9.0.0","dependencies":{"react":"1","vite":"1","vue":"3","svelte":"4","@angular/core":"18","electron":"30","@tauri-apps/api":"2"},"devDependencies":{"vitest":"1","@playwright/test":"1"}}"#,
        )
        .unwrap();
        std::fs::write(root.join("pnpm-lock.yaml"), "lockfileVersion: '9.0'\n").unwrap();
        std::fs::write(root.join("pom.xml"), "<project/>").unwrap();
        std::fs::write(root.join("build.gradle.kts"), "plugins { kotlin(\"jvm\") }").unwrap();
        std::fs::write(root.join("App.csproj"), "<Project/>").unwrap();
        std::fs::write(root.join("Gemfile"), "gem \"rails\"\n").unwrap();
        std::fs::write(
            root.join("composer.json"),
            r#"{"require":{"laravel/framework":"11"}}"#,
        )
        .unwrap();
        std::fs::write(root.join("Package.swift"), "// swift-tools-version: 6.0\n").unwrap();
        std::fs::write(
            root.join("requirements.txt"),
            "django==5\nflask==3\npytest==8\nruff==0.8\npsycopg==3\n",
        )
        .unwrap();
        std::fs::write(root.join("deno.json"), "{}\n").unwrap();
        std::fs::write(
            root.join("compose.yaml"),
            "services:\n  db:\n    image: postgres:16\n  cache:\n    image: redis:7\n  sql:\n    image: mysql:8\n",
        )
        .unwrap();
        std::fs::write(root.join("Dockerfile"), "FROM scratch\n").unwrap();
        std::fs::write(root.join("playwright.config.ts"), "export default {}\n").unwrap();

        let stack = crate::agentic::detect_stack(&root);
        let required = required_technologies(&stack);
        assert!(
            required.len() >= 20,
            "unexpectedly narrow detection: {required:?}"
        );
        for technology in &required {
            assert!(
                super::catalog::builtin_skill_pack(technology).is_some(),
                "detected technology {technology} has no archived catalog entry"
            );
        }
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn catalog_review_manifest_separates_source_checks_from_content_reviews() {
        let raw = include_str!("../../../docs/evidence/skill-pack-catalog-2026-11-09/review.json");
        let manifest: serde_json::Value = serde_json::from_str(raw).unwrap();
        assert_eq!(
            manifest["sourceCheckedAt"].as_str(),
            Some(BUILTIN_SOURCE_CHECKED_AT)
        );
        assert_eq!(
            manifest["contentReviewedAt"].as_str(),
            Some(BUILTIN_CONTENT_REVIEWED_AT)
        );
        assert_eq!(
            manifest["reviewWindowDays"].as_i64(),
            Some(SKILL_PACK_REVIEW_DAYS)
        );
        let packs = manifest["packs"].as_object().unwrap();
        for technology in BUILTIN_TECHNOLOGIES {
            assert!(
                packs.contains_key(*technology),
                "catalog review evidence is missing {technology}"
            );
        }
        for (technology, entry) in packs {
            let pack = super::catalog::builtin_skill_pack(technology)
                .unwrap_or_else(|| panic!("review evidence has unknown pack {technology}"));
            assert_eq!(
                entry["sourceCheckedAt"].as_str(),
                Some(pack.source_checked_at.as_str()),
                "source check date for {technology} must match its pack"
            );
            let mut expected = pack.source_urls.clone();
            expected.sort();
            let sources = entry["sources"].as_array().unwrap();
            let mut actual = sources
                .iter()
                .map(|source| source["url"].as_str().unwrap().to_string())
                .collect::<Vec<_>>();
            actual.sort();
            assert_eq!(actual, expected, "review sources for {technology}");
            for source in sources {
                let status = source["httpStatus"].as_u64().unwrap();
                assert!(
                    (200..=399).contains(&status),
                    "source {} for {technology} was not reachable",
                    source["url"]
                );
            }
            match entry["contentReview"].as_object() {
                Some(review) => {
                    assert_eq!(pack.review_basis, SkillReviewBasis::ContentReviewed);
                    assert_eq!(
                        review["reviewedAt"].as_str(),
                        Some(pack.content_reviewed_at.as_str())
                    );
                    assert_eq!(
                        review["reviewAfter"].as_str(),
                        Some(pack.review_after.as_str())
                    );
                    assert_eq!(review["scope"].as_str(), Some(pack.review_scope.as_str()));
                    let sections = review["sections"]
                        .as_array()
                        .unwrap()
                        .iter()
                        .map(|section| section.as_str().unwrap().to_string())
                        .collect::<Vec<_>>();
                    assert_eq!(sections, pack.reviewed_sections);
                }
                None => {
                    assert_eq!(
                        pack.review_basis,
                        SkillReviewBasis::SourceAvailabilityOnly,
                        "source-only evidence for {technology} must not claim content review"
                    );
                    assert!(pack.content_reviewed_at.is_empty());
                    assert!(pack.review_after.is_empty());
                    assert!(!pack.is_content_reviewed());
                }
            }
        }
    }
}
