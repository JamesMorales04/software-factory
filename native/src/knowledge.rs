//! Deterministic KnowledgeGap detection and persisted KnowledgePack identity.
//!
//! KnowledgeGap is the separate gate that authorizes bounded external research
//! by the Librarian; it is not a SkillGap. The Explorer inventories repository
//! manifests deterministically. The Librarian may only navigate after a named
//! library is evidenced by the request or StackProfile and is not already
//! pinned in the repository. Model text never decides that a gap exists, and
//! fetched documentation is untrusted evidence that never grants tools or
//! authority. Skill validation and SkillRevision live in `skill_registry`.

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

fn sha256_hex(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    digest.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn default_one() -> u32 {
    1
}

/// One library occurrence parsed from a committed manifest or lockfile.
/// Duplicate exact rows are merged with an explicit `occurrences` count, while
/// distinct manifests/sections remain separate rows and are never silently
/// collapsed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ManifestLibrary {
    pub name: String,
    pub version: Option<String>,
    #[serde(default)]
    pub version_constraint: String,
    #[serde(default)]
    pub pinned: bool,
    #[serde(default)]
    pub adapter: String,
    #[serde(default)]
    pub ecosystem: String,
    pub manifest: String,
    #[serde(default)]
    pub section: String,
    #[serde(default)]
    pub provenance: String,
    #[serde(default)]
    pub evidence_ref: String,
    #[serde(default = "default_one")]
    pub occurrences: u32,
}

impl Default for ManifestLibrary {
    fn default() -> Self {
        Self {
            name: String::new(),
            version: None,
            version_constraint: String::new(),
            pinned: false,
            adapter: String::new(),
            ecosystem: String::new(),
            manifest: String::new(),
            section: String::new(),
            provenance: String::new(),
            evidence_ref: String::new(),
            occurrences: default_one(),
        }
    }
}

/// Manifest-level evidence including adapter, ecosystem, kind, content digest
/// and provenance. Unsupported manifests are explicit records.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ManifestFile {
    pub path: String,
    pub adapter: String,
    pub ecosystem: String,
    pub kind: String,
    #[serde(default)]
    pub sha256: String,
    #[serde(default)]
    pub provenance: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VendorCacheEvidence {
    pub adapter: String,
    pub path: String,
    pub committed: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RepositoryInventory {
    pub manifests: Vec<String>,
    pub libraries: Vec<ManifestLibrary>,
    pub evidence_refs: Vec<String>,
    #[serde(default)]
    pub adapters: Vec<String>,
    #[serde(default)]
    pub manifest_records: Vec<ManifestFile>,
    #[serde(default)]
    pub unsupported_manifests: Vec<String>,
    #[serde(default)]
    pub vendor_cache: Vec<VendorCacheEvidence>,
    #[serde(default)]
    pub truncated: bool,
    #[serde(default)]
    pub skipped_entries: usize,
    #[serde(default)]
    pub provenance: String,
}

fn is_pinned_library_version(version: &str) -> bool {
    let version = version.trim();
    if version.is_empty()
        || version.starts_with(['^', '~', '>', '<', '='])
        || version.contains('*')
        || version.chars().any(char::is_whitespace)
        || version.eq_ignore_ascii_case("latest")
        || version.starts_with("workspace:")
    {
        return false;
    }
    let bare = version.strip_prefix('v').unwrap_or(version);
    let core = bare.split(['-', '+']).next().unwrap_or(bare);
    let parts: Vec<&str> = core.split('.').collect();
    parts.len() >= 3
        && parts.iter().all(|part| {
            !part.is_empty() && part.chars().all(|character| character.is_ascii_digit())
        })
}

impl RepositoryInventory {
    pub fn library(&self, name: &str) -> Option<&ManifestLibrary> {
        self.libraries
            .iter()
            .find(|library| library.name.eq_ignore_ascii_case(name))
    }

    pub fn libraries_named(&self, name: &str) -> Vec<&ManifestLibrary> {
        self.libraries
            .iter()
            .filter(|library| library.name.eq_ignore_ascii_case(name))
            .collect()
    }

    pub fn is_pinned(&self, name: &str) -> bool {
        self.libraries_named(name)
            .iter()
            .any(|library| library.pinned)
    }

    /// Normalized package names whose manifest/lockfile version is pinned.
    /// Evidence paths are intentionally excluded: paths are provenance, not
    /// installed libraries.
    pub fn pinned_libraries(&self) -> Vec<String> {
        let mut names = self
            .libraries
            .iter()
            .filter(|library| {
                library.pinned
                    || library
                        .version
                        .as_deref()
                        .is_some_and(is_pinned_library_version)
            })
            .map(|library| library.name.trim().to_ascii_lowercase())
            .filter(|name| !name.is_empty())
            .collect::<Vec<_>>();
        names.sort();
        names.dedup();
        names
    }
}

/// Parse committed manifest contents through the shared adapter registry.
pub fn parse_cargo_manifest(contents: &str, manifest: &str) -> Vec<ManifestLibrary> {
    crate::manifest_adapters::scan_contents(&std::collections::BTreeMap::from([(
        manifest.to_owned(),
        contents.to_owned(),
    )]))
    .libraries
    .into_iter()
    .filter(|library| library.adapter == "cargo")
    .collect()
}

/// Parse package.json through the shared adapter registry (manager selected
/// from committed lockfile evidence when available).
pub fn parse_package_json(contents: &str, manifest: &str) -> Vec<ManifestLibrary> {
    crate::manifest_adapters::scan_contents(&std::collections::BTreeMap::from([(
        manifest.to_owned(),
        contents.to_owned(),
    )]))
    .libraries
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct KnowledgeGap {
    pub library: String,
    pub query: String,
    pub reasons: Vec<String>,
    pub manifest_version: Option<String>,
    pub evidence_refs: Vec<String>,
}

/// A library is a knowledge gap only when it is explicitly evidenced by the
/// objective or the semantic skill needs and has no pinned repository entry.
/// Range/workspace/wildcard constraints are unpinned gaps; exact pins (or any
/// pinned lockfile entry) suppress the gap.
pub fn detect_knowledge_gap(
    inventory: &RepositoryInventory,
    objective: &str,
    skill_needs: &[String],
    library: &str,
    query: &str,
) -> Result<KnowledgeGap, String> {
    let library = library.trim();
    if library.is_empty()
        || library.len() > 64
        || !library
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'_' | b'-'))
    {
        return Err("library must be a bounded package name".into());
    }
    let query = query.trim();
    if query.is_empty() || query.len() > 500 || query.chars().any(char::is_control) {
        return Err("knowledge query must be 1-500 printable characters".into());
    }
    let lower_library = library.to_ascii_lowercase();
    let mentioned_in_objective = objective.to_ascii_lowercase().contains(&lower_library);
    let mentioned_in_skills = skill_needs.iter().any(|need| {
        need.to_ascii_lowercase().contains(&lower_library)
            || need.to_ascii_lowercase().contains("library")
    });
    if !mentioned_in_objective && !mentioned_in_skills {
        return Err(
            "the library is not evidenced by the request objective or semantic skill needs".into(),
        );
    }
    let mut reasons = Vec::new();
    if mentioned_in_objective {
        reasons.push("library is named in the request objective".into());
    }
    if mentioned_in_skills {
        reasons.push("semantic skill needs request external library knowledge".into());
    }
    let entries = inventory.libraries_named(library);
    let pinned_entry = entries.iter().find(|entry| {
        entry.pinned
            || entry
                .version
                .as_deref()
                .is_some_and(is_pinned_library_version)
    });
    if let Some(pinned) = pinned_entry {
        return Err(format!(
            "the library version is already pinned in {} via {} adapter; no knowledge gap",
            pinned.manifest, pinned.adapter
        ));
    }
    let manifest_version = entries
        .iter()
        .find_map(|entry| entry.version.clone().filter(|version| !version.is_empty()));
    if entries.is_empty() {
        reasons.push("the library is absent from known repository manifests".into());
    } else {
        for entry in &entries {
            reasons.push(format!(
                "repository manifest {} ({} adapter, {} section) has unpinned constraint `{}` ({} occurrence{})",
                entry.manifest,
                entry.adapter,
                entry.section,
                entry.version_constraint,
                entry.occurrences,
                if entry.occurrences == 1 { "" } else { "s" }
            ));
        }
    }
    if !inventory.unsupported_manifests.is_empty() {
        reasons.push(format!(
            "repository has {} unsupported manifest(s) inventoried as generic evidence",
            inventory.unsupported_manifests.len()
        ));
    }
    Ok(KnowledgeGap {
        library: library.to_owned(),
        query: query.to_owned(),
        reasons,
        manifest_version,
        evidence_refs: inventory.evidence_refs.clone(),
    })
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct KnowledgeSource {
    pub title: String,
    pub url: String,
    pub kind: String,
    pub snippet: String,
    #[serde(default)]
    pub reputation: Option<String>,
    #[serde(default)]
    pub benchmark_score: Option<f64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct KnowledgePack {
    pub library: String,
    pub library_id: String,
    pub query: String,
    pub sources: Vec<KnowledgeSource>,
    pub pack_sha256: String,
    pub fetched_at: String,
}

impl KnowledgePack {
    pub fn compute_sha256(&self) -> String {
        let canonical = serde_json::to_vec(&serde_json::json!({
            "library": self.library,
            "libraryId": self.library_id,
            "query": self.query,
            "sources": self.sources,
            "fetchedAt": self.fetched_at,
        }))
        .expect("knowledge pack is serializable");
        sha256_hex(&canonical)
    }

    pub fn seal(mut self) -> Self {
        self.pack_sha256 = self.compute_sha256();
        self
    }

    pub fn snippets(&self) -> String {
        self.sources
            .iter()
            .map(|source| format!("{}\n{}\n{}", source.title, source.url, source.snippet))
            .collect::<Vec<_>>()
            .join("\n\n")
    }
}

impl KnowledgeSource {
    /// Stable source reference exposed to skill proposals: the exact source URL.
    pub fn source_ref(&self) -> String {
        self.url.clone()
    }

    /// SHA-256 of the canonical persisted source object. Core validates skill
    /// proposal `sourceRefs` against this exact digest and a persisted pack.
    pub fn content_sha256(&self) -> String {
        let canonical = serde_json::to_vec(self).expect("knowledge source is serializable");
        sha256_hex(&canonical)
    }
}

impl KnowledgePack {
    pub fn verify_sha256(&self) -> bool {
        self.pack_sha256.len() == 64
            && self
                .pack_sha256
                .bytes()
                .all(|byte| byte.is_ascii_hexdigit())
            && self.compute_sha256() == self.pack_sha256
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn inventory() -> RepositoryInventory {
        RepositoryInventory {
            manifests: vec!["Cargo.toml".into()],
            libraries: parse_cargo_manifest(
                "[package]\nname=\"x\"\n[dependencies]\nserde = \"1.0.0\"\nchrono = \"*\"\n",
                "Cargo.toml",
            ),
            evidence_refs: vec!["Cargo.toml".into()],
            adapters: vec!["cargo".into()],
            manifest_records: Vec::new(),
            unsupported_manifests: Vec::new(),
            vendor_cache: Vec::new(),
            truncated: false,
            skipped_entries: 0,
            provenance: "test".into(),
        }
    }

    #[test]
    fn gap_requires_evidenced_and_unpinned_library() {
        let inventory = inventory();
        assert!(
            detect_knowledge_gap(
                &inventory,
                "add timezone-aware export using chrono",
                &[],
                "chrono",
                "timezone aware formatting"
            )
            .is_ok()
        );
        assert!(
            detect_knowledge_gap(&inventory, "add export", &[], "chrono", "query").is_err(),
            "a library absent from the objective and skill needs is not a gap"
        );
        assert!(
            detect_knowledge_gap(&inventory, "use serde", &[], "serde", "query").is_err(),
            "a pinned library is not a knowledge gap"
        );
        assert!(detect_knowledge_gap(&inventory, "use chrono", &[], "../chrono", "query").is_err());
    }

    #[test]
    fn package_json_is_inventoried_deterministically() {
        let libraries = parse_package_json(
            r#"{"dependencies":{"react":"1"},"devDependencies":{"vitest":"1"}}"#,
            "package.json",
        );
        assert_eq!(libraries.len(), 2);
        assert_eq!(libraries[0].name, "react");
    }

    #[test]
    fn monorepo_gap_detection_uses_all_adapters_and_pinned_semantics() {
        use crate::manifest_adapters::scan_contents;
        let contents = std::collections::BTreeMap::from([
            (
                "Cargo.toml".to_string(),
                "[workspace]\nmembers=[\"crates/app\"]\n[workspace.dependencies]\nserde = \"1.0.210\"\n".to_string(),
            ),
            (
                "crates/app/Cargo.toml".to_string(),
                "[package]\nname=\"app\"\nversion=\"0.1.0\"\n[dependencies]\ntokio = \"1\"\n".to_string(),
            ),
            (
                "web/package.json".to_string(),
                r#"{"dependencies":{"react":"18.3.1","vite":"^5.4.0"}}"#.to_string(),
            ),
            ("web/pnpm-lock.yaml".to_string(), "lockfileVersion: '9.0'\n".to_string()),
            (
                "service/pyproject.toml".to_string(),
                "[project]\ndependencies = [\"requests==2.32.3\", \"fastapi>=0.115\"]\n".to_string(),
            ),
            (
                "service/uv.lock".to_string(),
                "[[package]]\nname = \"requests\"\nversion = \"2.32.3\"\n".to_string(),
            ),
            (
                "go/go.mod".to_string(),
                "module example.com/x\n\nrequire github.com/gin-gonic/gin v1.10.0\n".to_string(),
            ),
            ("devenv.nix".to_string(), "{ }\n".to_string()),
        ]);
        let inventory = scan_contents(&contents);
        for (pinned, objective) in [
            ("serde", "use serde"),
            ("react", "use react"),
            ("requests", "use requests"),
            ("github.com/gin-gonic/gin", "use github.com/gin-gonic/gin"),
        ] {
            assert!(
                detect_knowledge_gap(&inventory, objective, &[], pinned, "query").is_err(),
                "{pinned} should be pinned in its manifest/lockfile"
            );
        }
        for (unpinned, objective) in [
            ("tokio", "use tokio"),
            ("vite", "use vite"),
            ("fastapi", "use fastapi"),
        ] {
            let gap = detect_knowledge_gap(&inventory, objective, &[], unpinned, "query")
                .expect("unpinned range should be a gap");
            assert!(
                gap.reasons.iter().any(|reason| reason.contains("unpinned")),
                "reasons: {:?}",
                gap.reasons
            );
        }
        let entry = inventory
            .libraries
            .iter()
            .find(|library| library.name == "serde")
            .unwrap();
        assert_eq!(entry.adapter, "cargo");
        assert_eq!(entry.manifest, "Cargo.toml");
        assert_eq!(entry.section, "workspace.dependencies");
        assert!(entry.pinned);
        assert!(!entry.provenance.is_empty());
    }

    #[test]
    fn pinned_libraries_are_libraries_not_evidence_refs() {
        let inventory = RepositoryInventory {
            manifests: vec!["Cargo.toml".into()],
            libraries: vec![
                ManifestLibrary {
                    name: "Chrono".into(),
                    version: Some("0.4.42".into()),
                    manifest: "Cargo.toml".into(),
                    ..Default::default()
                },
                ManifestLibrary {
                    name: "wildcard".into(),
                    version: Some("*".into()),
                    manifest: "Cargo.toml".into(),
                    ..Default::default()
                },
                ManifestLibrary {
                    name: "workspace-crate".into(),
                    version: Some("workspace:1".into()),
                    manifest: "Cargo.toml".into(),
                    ..Default::default()
                },
                ManifestLibrary {
                    name: "unpinned".into(),
                    version: None,
                    manifest: "Cargo.toml".into(),
                    ..Default::default()
                },
            ],
            evidence_refs: vec!["Cargo.toml".into(), "Cargo.lock".into()],
            ..Default::default()
        };
        assert_eq!(inventory.pinned_libraries(), vec!["chrono".to_string()]);
        assert!(
            !inventory
                .pinned_libraries()
                .iter()
                .any(|entry| entry == "Cargo.lock" || entry == "Cargo.toml"),
            "evidence paths must remain separate from installed libraries"
        );
    }
}
