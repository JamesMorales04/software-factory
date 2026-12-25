//! Canonical Skill Registry: immutable revisions, versioned validation policy,
//! deterministic SkillResolver, SkillGap and the KnowledgeGap/SkillGap planner.
//!
//! This module owns no network, model, tool or database access. A domain skill
//! is advisory untrusted context; it never grants tools, paths, scope, budget,
//! commands or approval. Core validates a `factory.skill_proposal.v1` against a
//! versioned `SkillPolicyRevision`, persisted `KnowledgePack` source digests,
//! the project licence policy and deterministic environment/catalog facts
//! before an immutable `SkillRevision` can exist.

use std::collections::BTreeSet;

use chrono::{DateTime, Duration, Utc};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::agent_runtime::discovery::KnowledgeProvenance;
use crate::knowledge::{KnowledgeGap, RepositoryInventory};
use crate::output_contracts::{
    SkillCompatibility, SkillContentSections, SkillProposal, SkillSourceRef,
};

pub const SKILL_POLICY_SCHEMA: &str = "factory.skill_policy.v1";

pub const SKILL_PROPOSAL_INVALID: &str = "SKILL_PROPOSAL_INVALID";
pub const SKILL_SOURCE_MISMATCH: &str = "SKILL_SOURCE_MISMATCH";
pub const SKILL_LICENSE_DENIED: &str = "SKILL_LICENSE_DENIED";
pub const SKILL_STALE: &str = "SKILL_STALE";
pub const SKILL_GAP: &str = "SKILL_GAP";

pub const WEEKLY_REVIEW_INTERVAL_DAYS: i64 = 7;
pub const PROJECT_PROMOTION_SUCCESSES: u32 = 2;

pub const SKILL_REVISION_SOURCE_PROPOSAL: &str = "PROPOSAL";
pub const SKILL_REVISION_SOURCE_LEGACY_AGENTIC: &str = "LEGACY_AGENTIC_SKILL";
pub const SKILL_REVISION_SOURCE_LEGACY_PACK: &str = "LEGACY_SKILL_PACK";

fn sha256_hex(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    digest.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn normalize(value: &str) -> String {
    value.trim().to_ascii_lowercase()
}

fn parse_rfc3339(value: &str) -> Option<DateTime<Utc>> {
    DateTime::parse_from_rfc3339(value)
        .ok()
        .map(|value| value.with_timezone(&Utc))
}

fn is_sha256(value: &str) -> bool {
    value.len() == 64
        && value
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum SkillStatus {
    Candidate,
    Active,
    Revoked,
    Expired,
}

impl SkillStatus {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Candidate => "CANDIDATE",
            Self::Active => "ACTIVE",
            Self::Revoked => "REVOKED",
            Self::Expired => "EXPIRED",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "CANDIDATE" => Some(Self::Candidate),
            "ACTIVE" => Some(Self::Active),
            "REVOKED" => Some(Self::Revoked),
            "EXPIRED" => Some(Self::Expired),
            _ => None,
        }
    }
}

#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, JsonSchema,
)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum SkillScope {
    Run,
    Project,
    Global,
}

impl SkillScope {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Run => "RUN",
            Self::Project => "PROJECT",
            Self::Global => "GLOBAL",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "RUN" => Some(Self::Run),
            "PROJECT" => Some(Self::Project),
            "GLOBAL" => Some(Self::Global),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub enum SkillSection {
    Purpose,
    BestPractices,
    AntiPatterns,
    SecurityNotes,
    Deprecations,
    Verification,
}

impl SkillSection {
    pub const ALL: [SkillSection; 6] = [
        Self::Purpose,
        Self::BestPractices,
        Self::AntiPatterns,
        Self::SecurityNotes,
        Self::Deprecations,
        Self::Verification,
    ];
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct SkillPolicyBounds {
    pub max_purpose_chars: u32,
    pub max_section_entries: u32,
    pub max_entry_chars: u32,
    pub max_source_refs: u32,
    pub max_content_bytes: u32,
    pub max_freshness_days: u32,
}

impl Default for SkillPolicyBounds {
    fn default() -> Self {
        Self {
            max_purpose_chars: 4_000,
            max_section_entries: 32,
            max_entry_chars: 1_000,
            max_source_refs: 16,
            max_content_bytes: 65_536,
            max_freshness_days: 366,
        }
    }
}

/// Versioned, immutable validation policy for skill proposals. Policy content
/// is bounded and fail-closed: an empty licence allow-list denies every
/// proposal until an explicit policy revision admits licences.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct SkillPolicyRevision {
    pub schema: String,
    pub revision: u32,
    pub bounds: SkillPolicyBounds,
    pub allowed_sections: Vec<SkillSection>,
    pub allowed_licenses: Vec<String>,
    pub denied_licenses: Vec<String>,
    pub allowed_provenance: Vec<KnowledgeProvenance>,
    pub forbidden_content_markers: Vec<String>,
    pub detect_secrets: bool,
    pub created_at: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub supersedes_revision: Option<u32>,
    pub content_sha256: String,
}

impl SkillPolicyRevision {
    pub fn default_v1() -> Self {
        let mut policy = Self {
            schema: SKILL_POLICY_SCHEMA.into(),
            revision: 1,
            bounds: SkillPolicyBounds::default(),
            allowed_sections: SkillSection::ALL.to_vec(),
            allowed_licenses: Vec::new(),
            denied_licenses: Vec::new(),
            allowed_provenance: vec![
                KnowledgeProvenance::OfficialDocumentation,
                KnowledgeProvenance::OfficialChangelog,
                KnowledgeProvenance::Standard,
                KnowledgeProvenance::CompatibilityData,
                KnowledgeProvenance::Context7Catalog,
            ],
            forbidden_content_markers: vec![
                "<|im_start|>".into(),
                "<|im_end|>".into(),
                "<!-- factory-".into(),
            ],
            detect_secrets: true,
            created_at: "2026-12-23T00:00:00Z".into(),
            supersedes_revision: None,
            content_sha256: String::new(),
        };
        policy.content_sha256 = policy.compute_content_sha256();
        policy
    }

    pub fn canonical_content(&self) -> serde_json::Value {
        serde_json::json!({
            "schema": self.schema,
            "revision": self.revision,
            "bounds": self.bounds,
            "allowedSections": self.allowed_sections,
            "allowedLicenses": self.allowed_licenses,
            "deniedLicenses": self.denied_licenses,
            "allowedProvenance": self.allowed_provenance,
            "forbiddenContentMarkers": self.forbidden_content_markers,
            "detectSecrets": self.detect_secrets,
            "createdAt": self.created_at,
            "supersedesRevision": self.supersedes_revision,
        })
    }

    pub fn compute_content_sha256(&self) -> String {
        let canonical = crate::agent_handoff::canonical_json(&self.canonical_content());
        sha256_hex(canonical.as_bytes())
    }

    pub fn seal(&mut self) {
        self.content_sha256 = self.compute_content_sha256();
    }

    pub fn validate(&self) -> Result<(), SkillRegistryError> {
        let invalid = |detail: &str| {
            SkillRegistryError::ProposalInvalid(format!("skill policy revision: {detail}"))
        };
        if self.schema != SKILL_POLICY_SCHEMA {
            return Err(invalid("unsupported policy schema"));
        }
        if self.revision == 0 {
            return Err(invalid("revision must be positive"));
        }
        if parse_rfc3339(&self.created_at).is_none() {
            return Err(invalid("createdAt must be RFC 3339"));
        }
        if self.bounds.max_purpose_chars == 0
            || self.bounds.max_section_entries == 0
            || self.bounds.max_entry_chars == 0
            || self.bounds.max_source_refs == 0
            || self.bounds.max_content_bytes == 0
            || self.bounds.max_freshness_days == 0
        {
            return Err(invalid("policy bounds must be positive"));
        }
        if self.allowed_sections.is_empty()
            || !self.allowed_sections.contains(&SkillSection::Purpose)
            || !self.allowed_sections.contains(&SkillSection::BestPractices)
        {
            return Err(invalid(
                "policy requires purpose and bestPractices sections",
            ));
        }
        for marker in &self.forbidden_content_markers {
            if marker.trim().is_empty() || marker.len() > 256 {
                return Err(invalid("forbidden content marker is empty or unbounded"));
            }
        }
        if !is_sha256(&self.content_sha256) || self.content_sha256 != self.compute_content_sha256()
        {
            return Err(invalid(
                "contentSha256 does not match canonical policy content",
            ));
        }
        if let Some(supersedes) = self.supersedes_revision
            && supersedes >= self.revision
        {
            return Err(invalid("supersedesRevision must be lower than revision"));
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct ProjectLicensePolicy {
    pub allowed_licenses: Vec<String>,
    pub denied_licenses: Vec<String>,
}

impl ProjectLicensePolicy {
    pub fn new(allowed_licenses: Vec<String>, denied_licenses: Vec<String>) -> Self {
        Self {
            allowed_licenses,
            denied_licenses,
        }
    }

    pub fn allow_only(licenses: &[&str]) -> Self {
        Self {
            allowed_licenses: licenses.iter().map(|license| (*license).into()).collect(),
            denied_licenses: Vec::new(),
        }
    }

    pub fn allows(&self, license: &str) -> bool {
        license_allowed_by(license, &self.allowed_licenses, &self.denied_licenses)
    }
}

fn license_tokens(value: &str) -> Vec<String> {
    value
        .split(|character: char| character.is_whitespace() || matches!(character, '(' | ')'))
        .map(normalize)
        .filter(|token| !token.is_empty() && !matches!(token.as_str(), "or" | "and" | "with"))
        .collect()
}

fn is_unknown_license(license: &str) -> bool {
    let normalized = normalize(license);
    normalized.is_empty()
        || matches!(
            normalized.as_str(),
            "unknown" | "none" | "noassertion" | "other"
        )
}

fn license_allowed_by(license: &str, allowed: &[String], denied: &[String]) -> bool {
    if is_unknown_license(license) {
        return false;
    }
    let normalized_license = normalize(license);
    let denied_tokens: BTreeSet<String> = denied
        .iter()
        .flat_map(|entry| {
            let mut tokens = license_tokens(entry);
            if tokens.is_empty() {
                tokens.push(normalize(entry));
            }
            tokens
        })
        .collect();
    let parsed_tokens = license_tokens(license);
    if normalized_license.is_empty() || parsed_tokens.is_empty() {
        return false;
    }
    if denied
        .iter()
        .any(|entry| normalize(entry) == normalized_license)
        || parsed_tokens
            .iter()
            .any(|token| denied_tokens.contains(token))
    {
        return false;
    }
    if allowed.is_empty() {
        return false;
    }
    if allowed
        .iter()
        .any(|entry| normalize(entry) == normalized_license)
    {
        return true;
    }
    let allowed_tokens: BTreeSet<String> = allowed
        .iter()
        .flat_map(|entry| license_tokens(entry))
        .collect();
    parsed_tokens
        .iter()
        .all(|token| allowed_tokens.contains(token))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum SkillRevisionSource {
    Proposal,
    LegacyAgenticSkill,
    LegacySkillPack,
}

impl SkillRevisionSource {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Proposal => SKILL_REVISION_SOURCE_PROPOSAL,
            Self::LegacyAgenticSkill => SKILL_REVISION_SOURCE_LEGACY_AGENTIC,
            Self::LegacySkillPack => SKILL_REVISION_SOURCE_LEGACY_PACK,
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value {
            SKILL_REVISION_SOURCE_PROPOSAL => Some(Self::Proposal),
            SKILL_REVISION_SOURCE_LEGACY_AGENTIC => Some(Self::LegacyAgenticSkill),
            SKILL_REVISION_SOURCE_LEGACY_PACK => Some(Self::LegacySkillPack),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SkillRevision {
    pub revision_id: String,
    pub skill_id: String,
    pub name: String,
    pub description: String,
    pub status: SkillStatus,
    pub scope: SkillScope,
    pub project_id: Option<String>,
    pub request_id: Option<String>,
    pub capability: String,
    pub content: String,
    pub content_sha256: String,
    pub sections: SkillContentSections,
    pub source_refs: Vec<SkillSourceRef>,
    pub provenance: String,
    pub license: String,
    pub compatibility: SkillCompatibility,
    pub review_after: String,
    pub created_at: String,
    pub supersedes_revision_id: Option<String>,
    pub owner_approved_by: Option<String>,
    pub license_reviewed_at: Option<String>,
    pub license_reviewed_by: Option<String>,
    pub last_reviewed_at: Option<String>,
    pub expires_at: Option<String>,
    pub source_kind: SkillRevisionSource,
    pub legacy_id: Option<String>,
}

impl SkillRevision {
    pub fn verify_integrity(&self) -> Result<(), SkillRegistryError> {
        let invalid =
            |detail: &str| SkillRegistryError::ProposalInvalid(format!("skill revision: {detail}"));
        if self.revision_id.trim().is_empty() || self.skill_id.trim().is_empty() {
            return Err(invalid("revisionId and skillId are required"));
        }
        if self.name.trim().is_empty() || self.capability.trim().is_empty() {
            return Err(invalid("name and capability are required"));
        }
        if !is_sha256(&self.content_sha256)
            || sha256_hex(self.content.as_bytes()) != self.content_sha256
        {
            return Err(invalid("content does not match contentSha256"));
        }
        if parse_rfc3339(&self.review_after).is_none() || parse_rfc3339(&self.created_at).is_none()
        {
            return Err(invalid("reviewAfter and createdAt must be RFC 3339"));
        }
        if let Some(expires_at) = &self.expires_at
            && parse_rfc3339(expires_at).is_none()
        {
            return Err(invalid("expiresAt must be RFC 3339"));
        }
        Ok(())
    }

    pub fn is_stale(&self, now: &str) -> bool {
        let (Some(now), Some(review_after)) =
            (parse_rfc3339(now), parse_rfc3339(&self.review_after))
        else {
            return true;
        };
        now >= review_after
    }

    pub fn is_expired(&self, now: &str) -> bool {
        if self.status == SkillStatus::Expired {
            return true;
        }
        let Some(expires_at) = &self.expires_at else {
            return false;
        };
        let (Some(now), Some(expires_at)) = (parse_rfc3339(now), parse_rfc3339(expires_at)) else {
            return true;
        };
        now >= expires_at
    }

    pub fn license_is_known(&self) -> bool {
        !is_unknown_license(&self.license)
    }

    pub fn license_reviewed(&self) -> bool {
        self.license_is_known() && self.license_reviewed_at.is_some()
    }

    pub fn is_compatible(&self, facts: &SkillValidationFacts) -> bool {
        compatibility_matches(&self.compatibility, &self.capability, facts)
    }

    /// Frozen session pin input for the SA-1 asset loader.
    pub fn frozen_revision(&self) -> crate::agent_assets::FrozenSkillRevision {
        crate::agent_assets::FrozenSkillRevision {
            skill_id: self.skill_id.clone(),
            revision_id: self.revision_id.clone(),
            content_sha256: self.content_sha256.clone(),
            origin: crate::agent_assets::SkillRevisionOrigin::Domain,
        }
    }

    /// Domain skill context input for a frozen bundle. The content bytes are
    /// the exact immutable revision content and their SHA-256 is contentSha256.
    pub fn domain_skill_input(&self) -> crate::agent_assets::DomainSkillInput {
        crate::agent_assets::DomainSkillInput {
            skill_id: self.skill_id.clone(),
            revision_id: self.revision_id.clone(),
            content: self.content.clone(),
            content_sha256: self.content_sha256.clone(),
        }
    }
}

/// Persisted KnowledgePack evidence available to proposal validation. The DB
/// layer derives this from `agentic_knowledge_packs` records and never accepts
/// model-supplied source digests.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PersistedKnowledgeSource {
    pub source_ref: String,
    pub sha256: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PersistedKnowledgePack {
    pub library: String,
    pub library_id: String,
    pub pack_sha256: String,
    pub sources: Vec<PersistedKnowledgeSource>,
}

impl PersistedKnowledgePack {
    pub fn from_knowledge_pack(pack: &crate::knowledge::KnowledgePack) -> Self {
        Self {
            library: pack.library.clone(),
            library_id: pack.library_id.clone(),
            pack_sha256: pack.pack_sha256.clone(),
            sources: pack
                .sources
                .iter()
                .map(|source| PersistedKnowledgeSource {
                    source_ref: source.source_ref(),
                    sha256: source.content_sha256(),
                })
                .collect(),
        }
    }

    pub fn validate(&self) -> Result<(), SkillRegistryError> {
        if self.library.trim().is_empty() || self.library_id.trim().is_empty() {
            return Err(SkillRegistryError::SourceMismatch(
                "persisted knowledge pack identity is empty".into(),
            ));
        }
        if !is_sha256(&self.pack_sha256) {
            return Err(SkillRegistryError::SourceMismatch(
                "persisted knowledge pack digest is invalid".into(),
            ));
        }
        if self.sources.is_empty() {
            return Err(SkillRegistryError::SourceMismatch(
                "persisted knowledge pack has no sources".into(),
            ));
        }
        for source in &self.sources {
            if source.source_ref.trim().is_empty() || !is_sha256(&source.sha256) {
                return Err(SkillRegistryError::SourceMismatch(
                    "persisted knowledge source identity is invalid".into(),
                ));
            }
        }
        Ok(())
    }
}

/// Deterministic stack, environment and catalog facts used for compatibility
/// validation and resolution. Pinned dependencies are facts only; they never
/// satisfy a SkillGap.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct SkillValidationFacts {
    pub project_id: Option<String>,
    pub request_id: Option<String>,
    pub languages: Vec<String>,
    pub frameworks: Vec<String>,
    pub versions: Vec<String>,
    pub catalog_capabilities: Vec<String>,
    pub pinned_libraries: Vec<String>,
}

impl SkillValidationFacts {
    pub fn from_stack(
        project_id: Option<&str>,
        request_id: Option<&str>,
        stack: &crate::agentic::StackProfile,
        inventory: &RepositoryInventory,
        environment_languages: &[String],
        environment_frameworks: &[String],
        catalog_capabilities: &[String],
    ) -> Self {
        let mut languages = stack.languages.clone();
        languages.extend(stack.runtimes.iter().cloned());
        languages.extend(environment_languages.iter().cloned());
        let mut frameworks = stack.frameworks.clone();
        frameworks.extend(stack.test_frameworks.iter().cloned());
        frameworks.extend(stack.browser.iter().cloned());
        // Other detected stack technologies (data stores, package managers,
        // build tools, infrastructure) are evidenced compatibility facts too:
        // the compatibility schema has no separate bucket for them, so a
        // domain skill for cargo, github-actions or postgres must be able to
        // declare its detected technology in frameworks without inventing a
        // fact that is not present in the frozen stack.
        frameworks.extend(stack.data.iter().cloned());
        frameworks.extend(stack.package_managers.iter().cloned());
        frameworks.extend(stack.build_tools.iter().cloned());
        frameworks.extend(stack.infra.iter().cloned());
        frameworks.extend(environment_frameworks.iter().cloned());
        let versions = stack
            .conventions
            .iter()
            .filter_map(|item| {
                item.split_once('=')
                    .map(|(_, value)| value.trim().to_owned())
            })
            .collect();
        Self {
            project_id: project_id.map(str::to_owned),
            request_id: request_id.map(str::to_owned),
            languages: normalize_list(languages),
            frameworks: normalize_list(frameworks),
            versions: normalize_list(versions),
            catalog_capabilities: normalize_list(catalog_capabilities.to_vec()),
            pinned_libraries: inventory.pinned_libraries(),
        }
    }

    fn contains(list: &[String], value: &str) -> bool {
        let value = normalize(value);
        list.iter().any(|entry| normalize(entry) == value)
    }

    pub fn has_language(&self, value: &str) -> bool {
        Self::contains(&self.languages, value)
    }

    pub fn has_framework(&self, value: &str) -> bool {
        Self::contains(&self.frameworks, value)
    }

    pub fn has_version(&self, value: &str) -> bool {
        Self::contains(&self.versions, value)
    }

    pub fn has_capability(&self, value: &str) -> bool {
        Self::contains(&self.catalog_capabilities, value)
    }
}

fn normalize_list(values: Vec<String>) -> Vec<String> {
    let mut values = values
        .into_iter()
        .map(|value| normalize(&value))
        .filter(|value| !value.is_empty())
        .collect::<Vec<_>>();
    values.sort();
    values.dedup();
    values
}

fn compatibility_matches(
    compatibility: &SkillCompatibility,
    capability: &str,
    facts: &SkillValidationFacts,
) -> bool {
    if compatibility.languages.is_empty() {
        return false;
    }
    let languages_match = compatibility
        .languages
        .iter()
        .any(|language| facts.has_language(language));
    if !languages_match {
        return false;
    }
    if !compatibility.frameworks.is_empty()
        && !compatibility
            .frameworks
            .iter()
            .any(|framework| facts.has_framework(framework))
    {
        return false;
    }
    if !compatibility.versions.is_empty()
        && !compatibility
            .versions
            .iter()
            .any(|version| facts.has_version(version))
    {
        return false;
    }
    // Fail closed: an empty or missing capability catalog never authorizes a
    // skill. There is no unaudited compatibility bypass.
    if !facts.has_capability(capability) {
        return false;
    }
    true
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum SkillRegistryError {
    #[error("{0}")]
    ProposalInvalid(String),
    #[error("{0}")]
    SourceMismatch(String),
    #[error("{0}")]
    LicenseDenied(String),
    #[error("{0}")]
    Stale(String),
    #[error("skill gap: {}", .0.reason.as_str())]
    SkillGap(Box<SkillGap>),
}

impl SkillRegistryError {
    pub fn code(&self) -> &'static str {
        match self {
            Self::ProposalInvalid(_) => SKILL_PROPOSAL_INVALID,
            Self::SourceMismatch(_) => SKILL_SOURCE_MISMATCH,
            Self::LicenseDenied(_) => SKILL_LICENSE_DENIED,
            Self::Stale(_) => SKILL_STALE,
            Self::SkillGap(_) => SKILL_GAP,
        }
    }
}

fn section_has_content(section: SkillSection, sections: &SkillContentSections) -> bool {
    match section {
        SkillSection::Purpose => !sections.purpose.trim().is_empty(),
        SkillSection::BestPractices => !sections.best_practices.is_empty(),
        SkillSection::AntiPatterns => !sections.anti_patterns.is_empty(),
        SkillSection::SecurityNotes => !sections.security_notes.is_empty(),
        SkillSection::Deprecations => !sections.deprecations.is_empty(),
        SkillSection::Verification => !sections.verification.is_empty(),
    }
}

fn proposal_texts(proposal: &SkillProposal) -> Vec<(&'static str, &str)> {
    let mut values = vec![
        ("name", proposal.name.as_str()),
        ("description", proposal.description.as_str()),
        ("capability", proposal.capability.as_str()),
        ("license", proposal.license.as_str()),
        ("sections.purpose", proposal.sections.purpose.as_str()),
    ];
    for (label, entries) in [
        ("sections.bestPractices", &proposal.sections.best_practices),
        ("sections.antiPatterns", &proposal.sections.anti_patterns),
        ("sections.securityNotes", &proposal.sections.security_notes),
        ("sections.deprecations", &proposal.sections.deprecations),
        ("sections.verification", &proposal.sections.verification),
    ] {
        for entry in entries {
            values.push((label, entry.as_str()));
        }
    }
    values
}

fn validate_policy_bounds_and_sections(
    proposal: &SkillProposal,
    policy: &SkillPolicyRevision,
) -> Result<(), SkillRegistryError> {
    let invalid = |detail: String| SkillRegistryError::ProposalInvalid(detail);
    for section in SkillSection::ALL {
        if !policy.allowed_sections.contains(&section)
            && section_has_content(section, &proposal.sections)
        {
            return Err(invalid(format!(
                "section {section:?} is not allowed by skill policy revision {}",
                policy.revision
            )));
        }
    }
    let bounds = &policy.bounds;
    if proposal.sections.purpose.chars().count() > bounds.max_purpose_chars as usize {
        return Err(invalid("sections.purpose exceeds policy bound".into()));
    }
    for (label, entries) in [
        ("bestPractices", &proposal.sections.best_practices),
        ("antiPatterns", &proposal.sections.anti_patterns),
        ("securityNotes", &proposal.sections.security_notes),
        ("deprecations", &proposal.sections.deprecations),
        ("verification", &proposal.sections.verification),
    ] {
        if entries.len() > bounds.max_section_entries as usize {
            return Err(invalid(format!(
                "sections.{label} exceeds policy entry bound"
            )));
        }
        for entry in entries {
            if entry.chars().count() > bounds.max_entry_chars as usize {
                return Err(invalid(format!(
                    "sections.{label} entry exceeds policy character bound"
                )));
            }
        }
    }
    if proposal.source_refs.len() > bounds.max_source_refs as usize {
        return Err(invalid("sourceRefs exceeds policy bound".into()));
    }
    Ok(())
}

fn validate_prohibited_and_secrets(
    proposal: &SkillProposal,
    policy: &SkillPolicyRevision,
) -> Result<(), SkillRegistryError> {
    for (label, value) in proposal_texts(proposal) {
        let lower = value.to_ascii_lowercase();
        for marker in &policy.forbidden_content_markers {
            if lower.contains(&marker.to_ascii_lowercase()) {
                return Err(SkillRegistryError::ProposalInvalid(format!(
                    "{label} contains prohibited content marker"
                )));
            }
        }
        if policy.detect_secrets && crate::environment_builder::util::redact(value) != value {
            return Err(SkillRegistryError::ProposalInvalid(format!(
                "{label} contains secret-shaped material"
            )));
        }
    }
    Ok(())
}

/// Validate a `factory.skill_proposal.v1` and build its immutable revision.
///
/// Unknown fields are rejected by the `SkillProposal` type itself. The
/// validator fails closed for policy bounds/sections, provenance, persisted
/// source references and exact digests, project/skill licence policy,
/// environment compatibility, freshness and secret/prohibited content. It
/// never returns an ACTIVE revision: activation is a separate Core decision.
pub fn validate_skill_proposal(
    proposal: &SkillProposal,
    policy: &SkillPolicyRevision,
    persisted_knowledge_packs: &[PersistedKnowledgePack],
    project_license_policy: &ProjectLicensePolicy,
    facts: &SkillValidationFacts,
    now: &str,
) -> Result<SkillRevision, SkillRegistryError> {
    policy.validate()?;
    proposal.validate_domain().map_err(|detail| {
        SkillRegistryError::ProposalInvalid(format!("skill proposal: {detail}"))
    })?;
    let now_time = parse_rfc3339(now)
        .ok_or_else(|| SkillRegistryError::ProposalInvalid("now must be RFC 3339".into()))?;

    validate_policy_bounds_and_sections(proposal, policy)?;

    if !policy.allowed_provenance.contains(&proposal.provenance) {
        return Err(SkillRegistryError::ProposalInvalid(format!(
            "provenance {:?} is not allowed by skill policy revision {}",
            proposal.provenance, policy.revision
        )));
    }

    let mut persisted_valid_sources = Vec::new();
    for pack in persisted_knowledge_packs {
        if pack.validate().is_err() {
            continue;
        }
        persisted_valid_sources.extend(
            pack.sources
                .iter()
                .map(|source| (source.source_ref.as_str(), source.sha256.as_str())),
        );
    }
    for source_ref in &proposal.source_refs {
        let matched = persisted_valid_sources.iter().any(|(reference, sha256)| {
            *reference == source_ref.source_ref && *sha256 == source_ref.sha256
        });
        if !matched {
            return Err(SkillRegistryError::SourceMismatch(format!(
                "sourceRef {} with digest {} does not match a persisted knowledge pack source",
                source_ref.source_ref, source_ref.sha256
            )));
        }
    }

    if !license_allowed_by(
        &proposal.license,
        &policy.allowed_licenses,
        &policy.denied_licenses,
    ) || !project_license_policy.allows(&proposal.license)
    {
        return Err(SkillRegistryError::LicenseDenied(format!(
            "license {} is not admitted by skill/project policy",
            proposal.license
        )));
    }

    let review_after = parse_rfc3339(&proposal.review_after).ok_or_else(|| {
        SkillRegistryError::ProposalInvalid("reviewAfter must be RFC 3339".into())
    })?;
    if now_time >= review_after {
        return Err(SkillRegistryError::Stale(
            "reviewAfter is not after the validation time".into(),
        ));
    }
    let max_review_after = now_time + Duration::days(i64::from(policy.bounds.max_freshness_days));
    if review_after > max_review_after {
        return Err(SkillRegistryError::Stale(format!(
            "reviewAfter exceeds the policy maximum freshness window of {} days",
            policy.bounds.max_freshness_days
        )));
    }

    if !compatibility_matches(&proposal.compatibility, &proposal.capability, facts) {
        return Err(SkillRegistryError::ProposalInvalid(
            "compatibility does not match stack/environment/catalog facts".into(),
        ));
    }

    validate_prohibited_and_secrets(proposal, policy)?;

    let content = crate::agent_handoff::canonical_json(&proposal.canonical_content());
    if sha256_hex(content.as_bytes()) != proposal.content_sha256 {
        return Err(SkillRegistryError::ProposalInvalid(
            "canonical proposal content does not match contentSha256".into(),
        ));
    }
    if content.len() > policy.bounds.max_content_bytes as usize {
        return Err(SkillRegistryError::ProposalInvalid(
            "canonical proposal content exceeds policy byte bound".into(),
        ));
    }

    let scope_tag = match facts.project_id.as_deref() {
        Some(project) => sha256_hex(project.as_bytes())[..16].to_owned(),
        None => "shared".to_owned(),
    };
    let revision_id = format!("srev-{scope_tag}-{}", proposal.content_sha256);
    let provenance = serde_json::to_value(proposal.provenance)
        .ok()
        .and_then(|value| value.as_str().map(str::to_owned))
        .ok_or_else(|| {
            SkillRegistryError::ProposalInvalid("provenance is not serializable".into())
        })?;

    let revision = SkillRevision {
        revision_id,
        skill_id: proposal.skill_id.clone(),
        name: proposal.name.clone(),
        description: proposal.description.clone(),
        status: SkillStatus::Candidate,
        scope: SkillScope::Run,
        project_id: facts.project_id.clone(),
        request_id: facts.request_id.clone(),
        capability: proposal.capability.clone(),
        content,
        content_sha256: proposal.content_sha256.clone(),
        sections: proposal.sections.clone(),
        source_refs: proposal.source_refs.clone(),
        provenance,
        license: proposal.license.clone(),
        compatibility: proposal.compatibility.clone(),
        review_after: proposal.review_after.clone(),
        created_at: now.to_owned(),
        supersedes_revision_id: proposal.supersedes_revision_id.clone(),
        owner_approved_by: None,
        license_reviewed_at: None,
        license_reviewed_by: None,
        last_reviewed_at: None,
        expires_at: None,
        source_kind: SkillRevisionSource::Proposal,
        legacy_id: None,
    };
    revision.verify_integrity()?;
    Ok(revision)
}

#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Ord, PartialOrd, Serialize, Deserialize, JsonSchema,
)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum SkillGapReason {
    NoActiveRevision,
    Stale,
    LicenseNotReviewed,
    Revoked,
    Expired,
    Incompatible,
    ScopeMismatch,
    Unlicensed,
}

impl SkillGapReason {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::NoActiveRevision => "NO_ACTIVE_REVISION",
            Self::Stale => "STALE",
            Self::LicenseNotReviewed => "LICENSE_NOT_REVIEWED",
            Self::Revoked => "REVOKED",
            Self::Expired => "EXPIRED",
            Self::Incompatible => "INCOMPATIBLE",
            Self::ScopeMismatch => "SCOPE_MISMATCH",
            Self::Unlicensed => "UNLICENSED",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "NO_ACTIVE_REVISION" => Some(Self::NoActiveRevision),
            "STALE" => Some(Self::Stale),
            "LICENSE_NOT_REVIEWED" => Some(Self::LicenseNotReviewed),
            "REVOKED" => Some(Self::Revoked),
            "EXPIRED" => Some(Self::Expired),
            "INCOMPATIBLE" => Some(Self::Incompatible),
            "SCOPE_MISMATCH" => Some(Self::ScopeMismatch),
            "UNLICENSED" => Some(Self::Unlicensed),
            _ => None,
        }
    }

    fn priority(self) -> u8 {
        match self {
            Self::Revoked => 0,
            Self::Expired => 1,
            Self::ScopeMismatch => 2,
            Self::Incompatible => 3,
            Self::Stale => 4,
            Self::Unlicensed => 5,
            Self::LicenseNotReviewed => 6,
            Self::NoActiveRevision => 7,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SkillGap {
    pub project_id: String,
    pub request_id: Option<String>,
    pub work_unit_id: Option<String>,
    pub role: String,
    pub capability: String,
    pub library: Option<String>,
    pub reason: SkillGapReason,
    pub candidate_revision_ids: Vec<String>,
    pub pinned_libraries: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SkillRequirement {
    pub project_id: String,
    #[serde(default)]
    pub request_id: Option<String>,
    #[serde(default)]
    pub work_unit_id: Option<String>,
    pub role: String,
    pub capability: String,
    #[serde(default)]
    pub library: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SkillResolution {
    pub revision: Option<SkillRevision>,
    pub gap: Option<SkillGap>,
}

impl SkillResolution {
    pub fn is_resolved(&self) -> bool {
        self.revision.is_some()
    }
}

fn scope_matches(revision: &SkillRevision, requirement: &SkillRequirement) -> bool {
    match revision.scope {
        SkillScope::Global => true,
        SkillScope::Project => {
            revision.project_id.as_deref() == Some(requirement.project_id.as_str())
        }
        SkillScope::Run => {
            if revision.project_id.as_deref() != Some(requirement.project_id.as_str()) {
                return false;
            }
            // A RUN revision without a request_id fails closed: it cannot be
            // matched to "any" request.
            match (
                revision.request_id.as_deref(),
                requirement.request_id.as_deref(),
            ) {
                (Some(revision_request), Some(requirement_request)) => {
                    !revision_request.trim().is_empty() && revision_request == requirement_request
                }
                _ => false,
            }
        }
    }
}

fn revision_matches_requirement(revision: &SkillRevision, requirement: &SkillRequirement) -> bool {
    let capability = normalize(&requirement.capability);
    let library = requirement.library.as_deref().map(normalize);
    let revision_capability = normalize(&revision.capability);
    let revision_skill_id = normalize(&revision.skill_id);
    let mut compatibility_names: BTreeSet<String> = revision
        .compatibility
        .languages
        .iter()
        .chain(revision.compatibility.frameworks.iter())
        .map(|value| normalize(value))
        .collect();
    compatibility_names.insert(revision_capability.clone());
    compatibility_names.insert(revision_skill_id.clone());
    let capability_match = capability.is_empty()
        || compatibility_names.contains(&capability)
        || revision.name.to_ascii_lowercase().contains(&capability);
    let library_match = library.as_ref().is_none_or(|library| {
        compatibility_names.contains(library)
            || revision_capability.contains(library)
            || revision.name.to_ascii_lowercase().contains(library)
            || revision
                .source_refs
                .iter()
                .any(|source| source.source_ref.to_ascii_lowercase().contains(library))
    });
    capability_match && library_match
}

fn revision_primary_gap(
    revision: &SkillRevision,
    requirement: &SkillRequirement,
    facts: &SkillValidationFacts,
    license_policy: &ProjectLicensePolicy,
    now: &str,
) -> Option<SkillGapReason> {
    if revision.status == SkillStatus::Revoked {
        return Some(SkillGapReason::Revoked);
    }
    if revision.status == SkillStatus::Expired || revision.is_expired(now) {
        return Some(SkillGapReason::Expired);
    }
    if !scope_matches(revision, requirement) {
        return Some(SkillGapReason::ScopeMismatch);
    }
    if revision.status == SkillStatus::Candidate {
        return Some(SkillGapReason::NoActiveRevision);
    }
    if !revision.is_compatible(facts) {
        return Some(SkillGapReason::Incompatible);
    }
    if revision.is_stale(now) {
        return Some(SkillGapReason::Stale);
    }
    if !revision.license_is_known() || !license_policy.allows(&revision.license) {
        return Some(SkillGapReason::Unlicensed);
    }
    if revision.license_reviewed_at.is_none() {
        return Some(SkillGapReason::LicenseNotReviewed);
    }
    None
}

fn scope_priority(scope: SkillScope) -> u8 {
    // Most specific scope wins: RUN (0) < PROJECT (1) < GLOBAL (2).
    match scope {
        SkillScope::Run => 0,
        SkillScope::Project => 1,
        SkillScope::Global => 2,
    }
}

/// Deterministic SkillResolver. It selects one exact usable revision or emits
/// a `SkillGap` with an exact reason. Lockfile pinned libraries are recorded as
/// facts only and never satisfy a SkillGap.
pub fn resolve_skill(
    requirement: &SkillRequirement,
    revisions: &[SkillRevision],
    facts: &SkillValidationFacts,
    license_policy: &ProjectLicensePolicy,
    now: &str,
) -> SkillResolution {
    let mut matching: Vec<(&SkillRevision, Option<SkillGapReason>)> = revisions
        .iter()
        .filter(|revision| revision_matches_requirement(revision, requirement))
        .map(|revision| {
            (
                revision,
                revision_primary_gap(revision, requirement, facts, license_policy, now),
            )
        })
        .collect();
    matching.sort_by(|left, right| {
        left.0
            .created_at
            .cmp(&right.0.created_at)
            .then_with(|| left.0.revision_id.cmp(&right.0.revision_id))
    });

    let mut usable: Vec<&SkillRevision> = matching
        .iter()
        .filter(|(_, reason)| reason.is_none())
        .map(|(revision, _)| *revision)
        .collect();
    usable.sort_by(|left, right| {
        scope_priority(left.scope)
            .cmp(&scope_priority(right.scope))
            .then_with(|| right.created_at.cmp(&left.created_at))
            .then_with(|| left.revision_id.cmp(&right.revision_id))
    });
    if let Some(revision) = usable.first() {
        return SkillResolution {
            revision: Some((*revision).clone()),
            gap: None,
        };
    }

    let candidate_revision_ids = matching
        .iter()
        .map(|(revision, _)| revision.revision_id.clone())
        .collect::<Vec<_>>();
    let reason = matching
        .iter()
        .filter_map(|(_, reason)| *reason)
        .min_by_key(|reason| reason.priority())
        .unwrap_or(SkillGapReason::NoActiveRevision);
    let gap = SkillGap {
        project_id: requirement.project_id.clone(),
        request_id: requirement.request_id.clone(),
        work_unit_id: requirement.work_unit_id.clone(),
        role: requirement.role.clone(),
        capability: requirement.capability.clone(),
        library: requirement.library.clone(),
        reason,
        candidate_revision_ids,
        pinned_libraries: facts.pinned_libraries.clone(),
    };
    SkillResolution {
        revision: None,
        gap: Some(gap),
    }
}

pub struct SkillResolver;

impl SkillResolver {
    pub fn resolve(
        &self,
        requirement: &SkillRequirement,
        revisions: &[SkillRevision],
        facts: &SkillValidationFacts,
        license_policy: &ProjectLicensePolicy,
        now: &str,
    ) -> SkillResolution {
        resolve_skill(requirement, revisions, facts, license_policy, now)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KnowledgeResolutionContext<'a> {
    pub inventory: &'a RepositoryInventory,
    pub objective: &'a str,
    pub skill_needs: &'a [String],
    pub query: &'a str,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LibrarianTaskBounds {
    pub max_sources: u32,
    pub max_query_chars: u32,
    pub max_source_chars: u32,
    pub max_proposal_bytes: u32,
}

impl Default for LibrarianTaskBounds {
    fn default() -> Self {
        Self {
            max_sources: 16,
            max_query_chars: 500,
            max_source_chars: 16 * 1024,
            max_proposal_bytes: 65_536,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LibrarianTaskPlan {
    pub role: String,
    pub action: String,
    pub capability: String,
    pub library: Option<String>,
    pub source_policy: String,
    pub allowed_provenance: Vec<KnowledgeProvenance>,
    pub bounds: LibrarianTaskBounds,
    pub license_policy: ProjectLicensePolicy,
    pub require_license_review: bool,
    pub supersedes_revision_id: Option<String>,
    pub knowledge_pack_sha256: Option<String>,
    pub depends_on: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "SCREAMING_SNAKE_CASE")]
pub enum SkillGapResolutionPlan {
    Resolved {
        #[serde(rename = "revisionId")]
        revision_id: String,
        #[serde(rename = "skillId")]
        skill_id: String,
        #[serde(rename = "contentSha256")]
        content_sha256: String,
        scope: SkillScope,
    },
    AuthorFromKnowledgePack {
        #[serde(rename = "skillGap")]
        skill_gap: Box<SkillGap>,
        task: Box<LibrarianTaskPlan>,
    },
    ResearchThenAuthor {
        #[serde(rename = "skillGap")]
        skill_gap: Box<SkillGap>,
        #[serde(rename = "knowledgeGap")]
        knowledge_gap: Box<KnowledgeGap>,
        research: Box<LibrarianTaskPlan>,
        author: Box<LibrarianTaskPlan>,
    },
    Unresolved {
        #[serde(rename = "skillGap")]
        skill_gap: Box<SkillGap>,
        #[serde(rename = "knowledgeGap")]
        knowledge_gap: Option<Box<KnowledgeGap>>,
    },
}

fn latest_matching_revision_id(
    revisions: &[SkillRevision],
    requirement: &SkillRequirement,
) -> Option<String> {
    revisions
        .iter()
        .filter(|revision| revision_matches_requirement(revision, requirement))
        .max_by(|left, right| {
            left.created_at
                .cmp(&right.created_at)
                .then_with(|| left.revision_id.cmp(&right.revision_id))
        })
        .map(|revision| revision.revision_id.clone())
}

/// Deterministic planning API for a SkillGap:
/// 1. resolve an existing usable revision;
/// 2. reuse a persisted KnowledgePack for the same library/capability;
/// 3. otherwise evaluate the separate KnowledgeGap gate and, only when it
///    authorizes bounded external research, plan a Librarian `research` task
///    followed by `skill-author` with bounded sources, limits and licence policy.
///
/// A lockfile-pinned library is not a KnowledgeGap, but it still does not remove
/// the SkillGap: no research is planned unless the KnowledgeGap gate admits it.
#[allow(clippy::too_many_arguments)]
pub fn plan_skill_gap_resolution(
    requirement: &SkillRequirement,
    revisions: &[SkillRevision],
    facts: &SkillValidationFacts,
    license_policy: &ProjectLicensePolicy,
    policy: &SkillPolicyRevision,
    persisted_knowledge_packs: &[PersistedKnowledgePack],
    knowledge_context: Option<&KnowledgeResolutionContext<'_>>,
    now: &str,
) -> SkillGapResolutionPlan {
    let resolution = resolve_skill(requirement, revisions, facts, license_policy, now);
    if let Some(revision) = resolution.revision {
        return SkillGapResolutionPlan::Resolved {
            revision_id: revision.revision_id,
            skill_id: revision.skill_id,
            content_sha256: revision.content_sha256,
            scope: revision.scope,
        };
    }
    let Some(skill_gap) = resolution.gap else {
        return SkillGapResolutionPlan::Unresolved {
            skill_gap: Box::new(SkillGap {
                project_id: requirement.project_id.clone(),
                request_id: requirement.request_id.clone(),
                work_unit_id: requirement.work_unit_id.clone(),
                role: requirement.role.clone(),
                capability: requirement.capability.clone(),
                library: requirement.library.clone(),
                reason: SkillGapReason::NoActiveRevision,
                candidate_revision_ids: Vec::new(),
                pinned_libraries: facts.pinned_libraries.clone(),
            }),
            knowledge_gap: None,
        };
    };
    let target_library = requirement.library.clone().or_else(|| {
        (!requirement.capability.trim().is_empty()).then(|| requirement.capability.clone())
    });
    let reusable_pack = target_library.as_deref().and_then(|library| {
        persisted_knowledge_packs.iter().find(|pack| {
            pack.validate().is_ok()
                && (normalize(&pack.library) == normalize(library)
                    || normalize(&pack.library_id) == normalize(library))
        })
    });
    let supersedes_revision_id = latest_matching_revision_id(revisions, requirement);
    let bounds = LibrarianTaskBounds {
        max_sources: policy.bounds.max_source_refs.min(16),
        max_query_chars: 500,
        max_source_chars: 16 * 1024,
        max_proposal_bytes: policy.bounds.max_content_bytes,
    };
    let allowed_provenance = policy.allowed_provenance.clone();
    if let Some(pack) = reusable_pack {
        let task = LibrarianTaskPlan {
            role: "librarian".into(),
            action: "skill-author".into(),
            capability: requirement.capability.clone(),
            library: target_library,
            source_policy: "PERSISTED_KNOWLEDGE_PACK_ONLY".into(),
            allowed_provenance,
            bounds,
            license_policy: license_policy.clone(),
            require_license_review: true,
            supersedes_revision_id,
            knowledge_pack_sha256: Some(pack.pack_sha256.clone()),
            depends_on: None,
        };
        return SkillGapResolutionPlan::AuthorFromKnowledgePack {
            skill_gap: Box::new(skill_gap),
            task: Box::new(task),
        };
    }

    let Some(context) = knowledge_context else {
        return SkillGapResolutionPlan::Unresolved {
            skill_gap: Box::new(skill_gap),
            knowledge_gap: None,
        };
    };
    let Some(library) = target_library else {
        return SkillGapResolutionPlan::Unresolved {
            skill_gap: Box::new(skill_gap),
            knowledge_gap: None,
        };
    };
    let knowledge_gap = match crate::knowledge::detect_knowledge_gap(
        context.inventory,
        context.objective,
        context.skill_needs,
        &library,
        context.query,
    ) {
        Ok(gap) => gap,
        Err(_) => {
            return SkillGapResolutionPlan::Unresolved {
                skill_gap: Box::new(skill_gap),
                knowledge_gap: None,
            };
        }
    };
    let research = LibrarianTaskPlan {
        role: "librarian".into(),
        action: "research".into(),
        capability: requirement.capability.clone(),
        library: Some(library.clone()),
        source_policy: "OFFICIAL_PRIMARY_SOURCES_ONLY".into(),
        allowed_provenance: allowed_provenance.clone(),
        bounds: bounds.clone(),
        license_policy: license_policy.clone(),
        require_license_review: true,
        supersedes_revision_id: None,
        knowledge_pack_sha256: None,
        depends_on: None,
    };
    let author = LibrarianTaskPlan {
        role: "librarian".into(),
        action: "skill-author".into(),
        capability: requirement.capability.clone(),
        library: Some(library),
        source_policy: "OFFICIAL_PRIMARY_SOURCES_ONLY".into(),
        allowed_provenance,
        bounds,
        license_policy: license_policy.clone(),
        require_license_review: true,
        supersedes_revision_id,
        knowledge_pack_sha256: None,
        depends_on: Some(format!("librarian:research:{}", requirement.capability)),
    };
    SkillGapResolutionPlan::ResearchThenAuthor {
        skill_gap: Box::new(skill_gap),
        knowledge_gap: Box::new(knowledge_gap),
        research: Box::new(research),
        author: Box::new(author),
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SkillUseRecord {
    pub id: String,
    pub revision_id: String,
    pub content_sha256: String,
    pub project_id: String,
    pub request_id: String,
    pub session_id: Option<String>,
    pub role: String,
    pub outcome: String,
    pub verified: bool,
    pub evidence: String,
    pub created_at: String,
}

pub const SKILL_PROJECTION_ROOT: &str = ".factory/skills";

/// Optional repository projection path for a skill revision copy. It is at
/// most a read-only projection under `<project>/.factory/skills/<id>/SKILL.md`
/// and is never the source of truth; the immutable `skill_revisions` row and
/// its `content_sha256` remain authoritative.
pub fn skill_projection_path(skill_id: &str) -> Result<String, SkillRegistryError> {
    if skill_id.is_empty()
        || skill_id.len() > 64
        || !skill_id.bytes().all(|byte| {
            byte.is_ascii_lowercase() || byte.is_ascii_digit() || matches!(byte, b'-' | b'_')
        })
    {
        return Err(SkillRegistryError::ProposalInvalid(
            "skill id is not a safe projection slug".into(),
        ));
    }
    Ok(format!("{SKILL_PROJECTION_ROOT}/{skill_id}/SKILL.md"))
}

/// Render a deterministic read-only Markdown projection for an immutable
/// revision. Callers may write it under the optional project path as a copy,
/// but must re-read the revision registry for truth and never execute its
/// verification notes as commands unless they match a frozen ActionSpec check.
pub fn render_skill_projection(revision: &SkillRevision) -> Result<String, SkillRegistryError> {
    revision.verify_integrity()?;
    let mut out = String::new();
    out.push_str("<!-- read-only projection; source of truth is the Skill Registry revision -->\n");
    out.push_str(&format!("# {}\n\n", revision.name));
    out.push_str(&format!("- skillId: {}\n", revision.skill_id));
    out.push_str(&format!("- revisionId: {}\n", revision.revision_id));
    out.push_str(&format!("- contentSha256: {}\n", revision.content_sha256));
    out.push_str(&format!("- scope: {}\n", revision.scope.as_str()));
    out.push_str(&format!("- status: {}\n\n", revision.status.as_str()));
    out.push_str("## Purpose\n\n");
    out.push_str(revision.sections.purpose.trim());
    out.push_str("\n\n");
    for (title, entries) in [
        ("Best practices", &revision.sections.best_practices),
        ("Anti-patterns", &revision.sections.anti_patterns),
        ("Security notes", &revision.sections.security_notes),
        ("Deprecations", &revision.sections.deprecations),
        (
            "Verification notes (advisory)",
            &revision.sections.verification,
        ),
    ] {
        if entries.is_empty() {
            continue;
        }
        out.push_str(&format!("## {title}\n\n"));
        for entry in entries {
            out.push_str(&format!("- {}\n", entry.trim()));
        }
        out.push('\n');
    }
    out.push_str("<!-- end read-only projection -->\n");
    Ok(out)
}

/// Domain skill verification notes are advisory text only. A command executes
/// only when its exact argv matches a frozen ActionSpec check allowlist.
pub fn command_matches_frozen_checks(argv: &[String], frozen_checks: &[Vec<String>]) -> bool {
    !argv.is_empty() && frozen_checks.iter().any(|check| check == argv)
}

pub fn weekly_review_after(now: &str) -> Option<String> {
    parse_rfc3339(now).map(|time| (time + Duration::days(WEEKLY_REVIEW_INTERVAL_DAYS)).to_rfc3339())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agent_runtime::discovery::KnowledgeProvenance;
    use crate::output_contracts::{
        SCHEMA_SKILL_PROPOSAL, SkillCompatibility, SkillContentSections, SkillProposal,
        SkillSourceRef,
    };

    const NOW: &str = "2026-12-23T00:00:00Z";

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

    fn policy() -> SkillPolicyRevision {
        let mut policy = SkillPolicyRevision::default_v1();
        policy.allowed_licenses = vec!["MIT".into(), "MIT OR Apache-2.0".into()];
        policy.denied_licenses = vec!["GPL-3.0-only".into()];
        policy.seal();
        policy
    }

    fn license_policy() -> ProjectLicensePolicy {
        ProjectLicensePolicy::allow_only(&["MIT", "MIT OR Apache-2.0"])
    }

    fn facts() -> SkillValidationFacts {
        SkillValidationFacts {
            project_id: Some("project-1".into()),
            request_id: Some("request-1".into()),
            languages: vec!["rust".into()],
            frameworks: vec![],
            versions: vec!["1.80.0".into()],
            catalog_capabilities: vec!["rust-testing".into()],
            pinned_libraries: vec!["chrono".into()],
        }
    }

    fn proposal(pack: &crate::knowledge::KnowledgePack) -> SkillProposal {
        let source = &pack.sources[0];
        let mut proposal = SkillProposal {
            schema: SCHEMA_SKILL_PROPOSAL.into(),
            skill_id: "rust-testing".into(),
            name: "Rust testing guidance".into(),
            description: "Advisory testing guidance derived from official documentation.".into(),
            capability: "rust-testing".into(),
            compatibility: SkillCompatibility {
                languages: vec!["rust".into()],
                frameworks: vec![],
                versions: vec!["1.80.0".into()],
            },
            sections: SkillContentSections {
                purpose: "Use deterministic tests with explicit assertions.".into(),
                best_practices: vec!["Assert observable failure behavior.".into()],
                anti_patterns: vec!["Do not depend on the network in unit tests.".into()],
                security_notes: vec![],
                deprecations: vec![],
                verification: vec!["Run cargo test.".into()],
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

    fn persisted(pack: &crate::knowledge::KnowledgePack) -> PersistedKnowledgePack {
        PersistedKnowledgePack::from_knowledge_pack(pack)
    }

    fn valid_revision() -> SkillRevision {
        let pack = pack();
        validate_skill_proposal(
            &proposal(&pack),
            &policy(),
            &[persisted(&pack)],
            &license_policy(),
            &facts(),
            NOW,
        )
        .unwrap()
    }

    fn active_revision() -> SkillRevision {
        let mut revision = valid_revision();
        revision.status = SkillStatus::Active;
        revision.license_reviewed_at = Some("2026-12-23T01:00:00Z".into());
        revision.license_reviewed_by = Some("owner".into());
        revision
    }

    #[test]
    fn validates_proposal_against_persisted_source_hash_and_policy() {
        let pack = pack();
        let revision = validate_skill_proposal(
            &proposal(&pack),
            &policy(),
            &[persisted(&pack)],
            &license_policy(),
            &facts(),
            NOW,
        )
        .unwrap();
        assert_eq!(revision.status, SkillStatus::Candidate);
        assert_eq!(revision.scope, SkillScope::Run);
        assert_eq!(revision.content_sha256, proposal(&pack).content_sha256);
        assert_eq!(
            sha256_hex(revision.content.as_bytes()),
            revision.content_sha256
        );
        assert!(revision.verify_integrity().is_ok());
        assert_eq!(revision.frozen_revision().revision_id, revision.revision_id);
    }

    #[test]
    fn rejects_wrong_source_hash_policy_license_and_freshness() {
        let pack = pack();
        let mut bad_source = proposal(&pack);
        bad_source.source_refs[0].sha256 = "b".repeat(64);
        bad_source.content_sha256 = bad_source.canonical_content_sha256();
        let error = validate_skill_proposal(
            &bad_source,
            &policy(),
            &[persisted(&pack)],
            &license_policy(),
            &facts(),
            NOW,
        )
        .unwrap_err();
        assert_eq!(error.code(), SKILL_SOURCE_MISMATCH);

        let mut unknown_pack = proposal(&pack);
        let error = validate_skill_proposal(
            &unknown_pack,
            &policy(),
            &[],
            &license_policy(),
            &facts(),
            NOW,
        )
        .unwrap_err();
        assert_eq!(error.code(), SKILL_SOURCE_MISMATCH);
        unknown_pack.description.clear();
        assert!(unknown_pack.validate_domain().is_err());

        let mut bad_license = proposal(&pack);
        bad_license.license = "GPL-3.0-only".into();
        bad_license.content_sha256 = bad_license.canonical_content_sha256();
        let error = validate_skill_proposal(
            &bad_license,
            &policy(),
            &[persisted(&pack)],
            &license_policy(),
            &facts(),
            NOW,
        )
        .unwrap_err();
        assert_eq!(error.code(), SKILL_LICENSE_DENIED);

        let mut stale = proposal(&pack);
        stale.review_after = "2026-12-22T00:00:00Z".into();
        stale.content_sha256 = stale.canonical_content_sha256();
        let error = validate_skill_proposal(
            &stale,
            &policy(),
            &[persisted(&pack)],
            &license_policy(),
            &facts(),
            NOW,
        )
        .unwrap_err();
        assert_eq!(error.code(), SKILL_STALE);

        let mut secret = proposal(&pack);
        secret.sections.purpose = format!("Use token ghp_{}", "a".repeat(36));
        secret.content_sha256 = secret.canonical_content_sha256();
        let error = validate_skill_proposal(
            &secret,
            &policy(),
            &[persisted(&pack)],
            &license_policy(),
            &facts(),
            NOW,
        )
        .unwrap_err();
        assert_eq!(error.code(), SKILL_PROPOSAL_INVALID);
    }

    #[test]
    fn proposal_contract_rejects_authority_tools_and_scope_grants() {
        let pack = pack();
        let mut value = serde_json::to_value(proposal(&pack)).unwrap();
        for forbidden in [
            "tools",
            "authority",
            "scopeGrant",
            "commands",
            "budget",
            "approve",
        ] {
            let mut mutated = value.clone();
            mutated[forbidden] = serde_json::json!([]);
            assert!(
                serde_json::from_value::<SkillProposal>(mutated).is_err(),
                "unknown authority field {forbidden} must be rejected"
            );
        }
        value["description"] = serde_json::json!("bounded");
        assert!(serde_json::from_value::<SkillProposal>(value).is_ok());
        let mut incompatible = proposal(&pack);
        incompatible.compatibility.languages = vec!["cobol".into()];
        incompatible.content_sha256 = incompatible.canonical_content_sha256();
        let error = validate_skill_proposal(
            &incompatible,
            &policy(),
            &[persisted(&pack)],
            &license_policy(),
            &facts(),
            NOW,
        )
        .unwrap_err();
        assert_eq!(error.code(), SKILL_PROPOSAL_INVALID);
    }

    #[test]
    fn resolver_is_deterministic_and_emits_exact_gap_reasons() {
        let revision = active_revision();
        let requirement = SkillRequirement {
            project_id: "project-1".into(),
            request_id: Some("request-1".into()),
            work_unit_id: Some("unit-1".into()),
            role: "implementer".into(),
            capability: "rust-testing".into(),
            library: None,
        };
        let resolution = resolve_skill(
            &requirement,
            std::slice::from_ref(&revision),
            &facts(),
            &license_policy(),
            "2026-12-23T02:00:00Z",
        );
        assert_eq!(
            resolution.revision.unwrap().revision_id,
            revision.revision_id
        );

        let empty = resolve_skill(
            &requirement,
            &[],
            &facts(),
            &license_policy(),
            "2026-12-23T02:00:00Z",
        );
        assert_eq!(empty.gap.unwrap().reason, SkillGapReason::NoActiveRevision);

        let mut stale = revision.clone();
        stale.review_after = "2026-12-22T00:00:00Z".into();
        assert_eq!(
            resolve_skill(
                &requirement,
                &[stale],
                &facts(),
                &license_policy(),
                "2026-12-23T02:00:00Z"
            )
            .gap
            .unwrap()
            .reason,
            SkillGapReason::Stale
        );

        let mut unreviewed = revision.clone();
        unreviewed.license_reviewed_at = None;
        assert_eq!(
            resolve_skill(
                &requirement,
                &[unreviewed],
                &facts(),
                &license_policy(),
                "2026-12-23T02:00:00Z"
            )
            .gap
            .unwrap()
            .reason,
            SkillGapReason::LicenseNotReviewed
        );

        let mut revoked = revision.clone();
        revoked.status = SkillStatus::Revoked;
        assert_eq!(
            resolve_skill(
                &requirement,
                &[revoked],
                &facts(),
                &license_policy(),
                "2026-12-23T02:00:00Z"
            )
            .gap
            .unwrap()
            .reason,
            SkillGapReason::Revoked
        );

        let mut expired = revision.clone();
        expired.expires_at = Some("2026-12-22T00:00:00Z".into());
        assert_eq!(
            resolve_skill(
                &requirement,
                &[expired],
                &facts(),
                &license_policy(),
                "2026-12-23T02:00:00Z"
            )
            .gap
            .unwrap()
            .reason,
            SkillGapReason::Expired
        );

        let mut incompatible = revision.clone();
        incompatible.compatibility.languages = vec!["cobol".into()];
        assert_eq!(
            resolve_skill(
                &requirement,
                &[incompatible],
                &facts(),
                &license_policy(),
                "2026-12-23T02:00:00Z"
            )
            .gap
            .unwrap()
            .reason,
            SkillGapReason::Incompatible
        );

        let mut other_project = revision.clone();
        other_project.project_id = Some("project-2".into());
        assert_eq!(
            resolve_skill(
                &requirement,
                &[other_project],
                &facts(),
                &license_policy(),
                "2026-12-23T02:00:00Z"
            )
            .gap
            .unwrap()
            .reason,
            SkillGapReason::ScopeMismatch
        );

        let mut unlicensed = revision;
        unlicensed.license = "UNKNOWN".into();
        assert_eq!(
            resolve_skill(
                &requirement,
                &[unlicensed],
                &facts(),
                &license_policy(),
                "2026-12-23T02:00:00Z"
            )
            .gap
            .unwrap()
            .reason,
            SkillGapReason::Unlicensed
        );
    }

    #[test]
    fn resolver_prefers_project_scope_then_global_then_run_and_ignores_pins() {
        let mut base = active_revision();
        base.scope = SkillScope::Global;
        base.project_id = None;
        base.revision_id = "rev-global".into();
        let mut global = base.clone();
        global.created_at = "2026-12-23T03:00:00Z".into();

        let mut project = base.clone();
        project.scope = SkillScope::Project;
        project.project_id = Some("project-1".into());
        project.revision_id = "rev-project".into();
        project.created_at = "2026-12-23T01:00:00Z".into();

        let requirement = SkillRequirement {
            project_id: "project-1".into(),
            request_id: Some("request-1".into()),
            work_unit_id: Some("unit-1".into()),
            role: "implementer".into(),
            capability: "rust-testing".into(),
            library: None,
        };
        let resolution = resolve_skill(
            &requirement,
            &[global.clone(), project.clone()],
            &facts(),
            &license_policy(),
            "2026-12-23T04:00:00Z",
        );
        assert_eq!(resolution.revision.unwrap().revision_id, "rev-project");

        // No revision for a pinned lockfile library still yields SkillGap.
        let mut pinned_facts = facts();
        pinned_facts.pinned_libraries = vec!["rusqlite".into()];
        let pinned_requirement = SkillRequirement {
            capability: "sqlite-access".into(),
            library: Some("rusqlite".into()),
            ..requirement.clone()
        };
        let gap = resolve_skill(
            &pinned_requirement,
            &[],
            &pinned_facts,
            &license_policy(),
            "2026-12-23T04:00:00Z",
        )
        .gap
        .unwrap();
        assert_eq!(gap.reason, SkillGapReason::NoActiveRevision);
        assert_eq!(gap.pinned_libraries, vec!["rusqlite".to_string()]);
    }

    #[test]
    fn plan_separates_knowledge_pack_reuse_knowledge_gap_and_pinned_skill_gap() {
        let pack = pack();
        let revision = active_revision();
        let requirement = SkillRequirement {
            project_id: "project-1".into(),
            request_id: Some("request-1".into()),
            work_unit_id: Some("unit-1".into()),
            role: "implementer".into(),
            capability: "chrono-formatting".into(),
            library: Some("chrono".into()),
        };
        let facts = SkillValidationFacts {
            catalog_capabilities: vec!["chrono-formatting".into()],
            ..facts()
        };
        let resolved = plan_skill_gap_resolution(
            &requirement,
            &[SkillRevision {
                capability: "chrono-formatting".into(),
                compatibility: SkillCompatibility {
                    languages: vec!["rust".into()],
                    ..revision.compatibility.clone()
                },
                ..revision.clone()
            }],
            &facts,
            &license_policy(),
            &policy(),
            &[persisted(&pack)],
            None,
            NOW,
        );
        assert!(matches!(resolved, SkillGapResolutionPlan::Resolved { .. }));

        let author = plan_skill_gap_resolution(
            &requirement,
            &[],
            &facts,
            &license_policy(),
            &policy(),
            &[persisted(&pack)],
            None,
            NOW,
        );
        match author {
            SkillGapResolutionPlan::AuthorFromKnowledgePack { skill_gap, task } => {
                assert_eq!(skill_gap.reason, SkillGapReason::NoActiveRevision);
                assert_eq!(task.action, "skill-author");
                assert_eq!(task.knowledge_pack_sha256, Some(pack.pack_sha256.clone()));
                assert!(task.require_license_review);
            }
            other => panic!("unexpected plan: {other:?}"),
        }

        let inventory = RepositoryInventory {
            manifests: vec!["Cargo.toml".into()],
            libraries: vec![],
            evidence_refs: vec!["Cargo.toml".into()],
            ..Default::default()
        };
        let context = KnowledgeResolutionContext {
            inventory: &inventory,
            objective: "add chrono export",
            skill_needs: &[],
            query: "format timestamps",
        };
        let research = plan_skill_gap_resolution(
            &requirement,
            &[],
            &facts,
            &license_policy(),
            &policy(),
            &[],
            Some(&context),
            NOW,
        );
        match research {
            SkillGapResolutionPlan::ResearchThenAuthor {
                research, author, ..
            } => {
                assert_eq!(research.action, "research");
                assert_eq!(author.action, "skill-author");
                assert!(author.depends_on.is_some());
                assert!(!research.allowed_provenance.is_empty());
                assert_eq!(research.license_policy, license_policy());
            }
            other => panic!("unexpected plan: {other:?}"),
        }

        let pinned_inventory = RepositoryInventory {
            manifests: vec!["Cargo.toml".into()],
            libraries: vec![crate::knowledge::ManifestLibrary {
                name: "chrono".into(),
                version: Some("0.4.42".into()),
                manifest: "Cargo.toml".into(),
                ..Default::default()
            }],
            evidence_refs: vec!["Cargo.toml".into()],
            ..Default::default()
        };
        let pinned_context = KnowledgeResolutionContext {
            inventory: &pinned_inventory,
            ..context
        };
        let pinned = plan_skill_gap_resolution(
            &requirement,
            &[],
            &facts,
            &license_policy(),
            &policy(),
            &[],
            Some(&pinned_context),
            NOW,
        );
        match pinned {
            SkillGapResolutionPlan::Unresolved {
                skill_gap,
                knowledge_gap,
            } => {
                assert_eq!(skill_gap.reason, SkillGapReason::NoActiveRevision);
                assert!(
                    knowledge_gap.is_none(),
                    "pinned library must not produce a KnowledgeGap"
                );
            }
            other => panic!("pinned library must stay a SkillGap, got {other:?}"),
        }
    }
    #[test]
    fn empty_catalog_fails_closed_for_compatibility_and_validation() {
        let pack = pack();
        let mut facts = facts();
        facts.catalog_capabilities.clear();
        let revision = active_revision();
        assert!(!revision.is_compatible(&facts));
        let error = validate_skill_proposal(
            &proposal(&pack),
            &policy(),
            &[persisted(&pack)],
            &license_policy(),
            &facts,
            NOW,
        )
        .unwrap_err();
        assert_eq!(error.code(), SKILL_PROPOSAL_INVALID);
        let requirement = SkillRequirement {
            project_id: "project-1".into(),
            request_id: Some("request-1".into()),
            work_unit_id: None,
            role: "implementer".into(),
            capability: "rust-testing".into(),
            library: None,
        };
        let resolution = resolve_skill(
            &requirement,
            &[revision],
            &facts,
            &license_policy(),
            "2026-12-23T02:00:00Z",
        );
        assert!(resolution.revision.is_none());
        assert_eq!(
            resolution.gap.expect("gap").reason,
            SkillGapReason::Incompatible
        );
    }

    #[test]
    fn from_stack_includes_detected_infra_and_build_tools_as_compatibility_facts() {
        let stack = crate::agentic::StackProfile {
            languages: vec!["rust".into()],
            build_tools: vec!["cargo".into()],
            package_managers: vec!["cargo".into()],
            infra: vec!["github-actions".into()],
            ..crate::agentic::StackProfile::default()
        };
        let inventory = RepositoryInventory::default();
        let facts = SkillValidationFacts::from_stack(
            Some("project-1"),
            Some("request-1"),
            &stack,
            &inventory,
            &[],
            &[],
            &["rust".into(), "cargo".into(), "github-actions".into()],
        );
        assert!(facts.has_language("rust"));
        assert!(facts.has_framework("cargo"));
        assert!(facts.has_framework("github-actions"));
        assert!(facts.has_capability("github-actions"));
    }

    #[test]
    fn from_stack_derives_pinned_libraries_from_inventory_not_evidence_refs() {
        let stack = crate::agentic::StackProfile {
            languages: vec!["rust".into()],
            evidence_refs: vec!["Cargo.toml".into(), "README.md".into()],
            ..crate::agentic::StackProfile::default()
        };
        let inventory = RepositoryInventory {
            manifests: vec!["Cargo.toml".into()],
            libraries: vec![
                crate::knowledge::ManifestLibrary {
                    name: "chrono".into(),
                    version: Some("0.4.42".into()),
                    manifest: "Cargo.toml".into(),
                    ..Default::default()
                },
                crate::knowledge::ManifestLibrary {
                    name: "unpinned".into(),
                    version: None,
                    manifest: "Cargo.toml".into(),
                    ..Default::default()
                },
                crate::knowledge::ManifestLibrary {
                    name: "wildcard".into(),
                    version: Some("*".into()),
                    manifest: "Cargo.toml".into(),
                    ..Default::default()
                },
                crate::knowledge::ManifestLibrary {
                    name: "workspace-crate".into(),
                    version: Some("workspace:1".into()),
                    manifest: "Cargo.toml".into(),
                    ..Default::default()
                },
            ],
            evidence_refs: vec!["Cargo.toml".into(), "README.md".into()],
            ..Default::default()
        };
        let facts = SkillValidationFacts::from_stack(
            Some("project-1"),
            Some("request-1"),
            &stack,
            &inventory,
            &[],
            &[],
            &["rust-testing".to_string()],
        );
        assert_eq!(facts.pinned_libraries, vec!["chrono".to_string()]);
        assert!(
            !facts
                .pinned_libraries
                .iter()
                .any(|library| library == "Cargo.toml" || library == "README.md"),
            "evidence paths must never become pinned libraries"
        );
    }

    #[test]
    fn scope_precedence_prefers_run_then_project_then_global_and_run_requires_request() {
        let base = active_revision();
        let mut run = base.clone();
        run.revision_id = "rev-run".into();
        run.scope = SkillScope::Run;
        run.project_id = Some("project-1".into());
        run.request_id = Some("request-1".into());
        run.created_at = "2026-12-23T01:00:00Z".into();
        let mut project = base.clone();
        project.revision_id = "rev-project".into();
        project.scope = SkillScope::Project;
        project.project_id = Some("project-1".into());
        project.request_id = None;
        project.created_at = "2026-12-23T03:00:00Z".into();
        let mut global = base.clone();
        global.revision_id = "rev-global".into();
        global.scope = SkillScope::Global;
        global.project_id = None;
        global.request_id = None;
        global.created_at = "2026-12-23T04:00:00Z".into();
        let requirement = SkillRequirement {
            project_id: "project-1".into(),
            request_id: Some("request-1".into()),
            work_unit_id: None,
            role: "implementer".into(),
            capability: "rust-testing".into(),
            library: None,
        };
        let selected = resolve_skill(
            &requirement,
            &[global.clone(), project.clone(), run.clone()],
            &facts(),
            &license_policy(),
            "2026-12-23T05:00:00Z",
        )
        .revision
        .expect("run revision selected");
        assert_eq!(selected.revision_id, "rev-run");

        let mut unbound_run = run.clone();
        unbound_run.revision_id = "rev-run-unbound".into();
        unbound_run.request_id = None;
        let selected = resolve_skill(
            &requirement,
            &[global.clone(), project.clone(), unbound_run.clone()],
            &facts(),
            &license_policy(),
            "2026-12-23T05:00:00Z",
        )
        .revision
        .expect("unbound run must not match any request");
        assert_eq!(selected.revision_id, "rev-project");

        let only_unbound = resolve_skill(
            &requirement,
            &[unbound_run],
            &facts(),
            &license_policy(),
            "2026-12-23T05:00:00Z",
        );
        assert!(only_unbound.revision.is_none());
        assert_eq!(
            only_unbound.gap.expect("gap").reason,
            SkillGapReason::ScopeMismatch
        );

        let no_request_requirement = SkillRequirement {
            request_id: None,
            ..requirement
        };
        let no_request = resolve_skill(
            &no_request_requirement,
            &[run],
            &facts(),
            &license_policy(),
            "2026-12-23T05:00:00Z",
        );
        assert!(
            no_request.revision.is_none(),
            "RUN revision requires a matching request id on both sides"
        );
    }

    #[test]
    fn projection_is_read_only_copy_and_commands_need_frozen_check_match() {
        let revision = active_revision();
        let path = skill_projection_path("rust-testing").unwrap();
        assert_eq!(path, ".factory/skills/rust-testing/SKILL.md");
        assert!(skill_projection_path("../escape").is_err());
        let projection = render_skill_projection(&revision).unwrap();
        assert!(projection.contains("read-only projection"));
        assert!(projection.contains(&revision.content_sha256));
        let argv = vec!["cargo".to_string(), "test".to_string()];
        assert!(command_matches_frozen_checks(
            &argv,
            &[vec!["cargo".to_string(), "test".to_string()]]
        ));
        assert!(!command_matches_frozen_checks(
            &argv,
            &[vec!["cargo".to_string(), "check".to_string()]]
        ));
        assert!(!command_matches_frozen_checks(&[], &[]));
    }
}
