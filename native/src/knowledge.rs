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

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ManifestLibrary {
    pub name: String,
    pub version: Option<String>,
    pub manifest: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RepositoryInventory {
    pub manifests: Vec<String>,
    pub libraries: Vec<ManifestLibrary>,
    pub evidence_refs: Vec<String>,
}

fn is_pinned_library_version(version: &str) -> bool {
    let version = version.trim();
    !version.is_empty() && version != "*" && !version.starts_with("workspace:")
}

impl RepositoryInventory {
    pub fn library(&self, name: &str) -> Option<&ManifestLibrary> {
        self.libraries
            .iter()
            .find(|library| library.name.eq_ignore_ascii_case(name))
    }

    /// Normalized package names whose manifest/lockfile version is pinned.
    /// Evidence paths are intentionally excluded: paths are provenance, not
    /// installed libraries.
    pub fn pinned_libraries(&self) -> Vec<String> {
        let mut names = self
            .libraries
            .iter()
            .filter(|library| {
                library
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

/// Parse the `[dependencies]`, `[dev-dependencies]` and
/// `[build-dependencies]` sections of a Cargo manifest. This intentionally
/// handles the plain `name = "version"` form deterministically and leaves more
/// complex tables with an unknown version.
pub fn parse_cargo_manifest(contents: &str, manifest: &str) -> Vec<ManifestLibrary> {
    let mut libraries = Vec::new();
    let mut in_dependencies = false;
    for line in contents.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with('[') {
            in_dependencies = matches!(
                trimmed,
                "[dependencies]" | "[dev-dependencies]" | "[build-dependencies]"
            );
            continue;
        }
        if !in_dependencies || trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let Some((name, value)) = trimmed.split_once('=') else {
            continue;
        };
        let name = name.trim().trim_matches('"');
        if name.is_empty() {
            continue;
        }
        let value = value.trim();
        let version = if value.starts_with('"') {
            value
                .trim_matches('"')
                .split(',')
                .next()
                .map(str::trim)
                .filter(|version| !version.is_empty())
                .map(str::to_owned)
        } else {
            None
        };
        libraries.push(ManifestLibrary {
            name: name.to_owned(),
            version,
            manifest: manifest.to_owned(),
        });
    }
    libraries
}

pub fn parse_package_json(contents: &str, manifest: &str) -> Vec<ManifestLibrary> {
    let Ok(value) = serde_json::from_str::<serde_json::Value>(contents) else {
        return Vec::new();
    };
    let mut libraries = Vec::new();
    for section in ["dependencies", "devDependencies", "peerDependencies"] {
        let Some(object) = value.get(section).and_then(|value| value.as_object()) else {
            continue;
        };
        for (name, version) in object {
            libraries.push(ManifestLibrary {
                name: name.clone(),
                version: version.as_str().map(str::to_owned),
                manifest: manifest.to_owned(),
            });
        }
    }
    libraries.sort_by(|left, right| left.name.cmp(&right.name));
    libraries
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
/// objective or the semantic skill needs and is not already pinned in a
/// repository manifest.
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
    if let Some(manifest_library) = inventory.library(library) {
        let manifest_version = manifest_library.version.clone();
        if manifest_version
            .as_deref()
            .is_some_and(is_pinned_library_version)
        {
            return Err(
                "the library version is already pinned in the repository manifest; no knowledge gap"
                    .into(),
            );
        }
        if manifest_version
            .as_deref()
            .is_some_and(|version| !version.trim().is_empty())
        {
            reasons.push(format!(
                "repository manifest contains an unpinned {} version",
                library
            ));
        } else {
            reasons.push(format!(
                "repository manifest records {} without a pinned version",
                library
            ));
        }
        return Ok(KnowledgeGap {
            library: library.to_owned(),
            query: query.to_owned(),
            reasons,
            manifest_version,
            evidence_refs: inventory.evidence_refs.clone(),
        });
    }
    reasons.push("the library is absent from known repository manifests".into());
    Ok(KnowledgeGap {
        library: library.to_owned(),
        query: query.to_owned(),
        reasons,
        manifest_version: None,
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
                "[package]\nname=\"x\"\n[dependencies]\nserde = \"1\"\nchrono = \"*\"\n",
                "Cargo.toml",
            ),
            evidence_refs: vec!["Cargo.toml".into()],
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
    fn pinned_libraries_are_libraries_not_evidence_refs() {
        let inventory = RepositoryInventory {
            manifests: vec!["Cargo.toml".into()],
            libraries: vec![
                ManifestLibrary {
                    name: "Chrono".into(),
                    version: Some("0.4.42".into()),
                    manifest: "Cargo.toml".into(),
                },
                ManifestLibrary {
                    name: "wildcard".into(),
                    version: Some("*".into()),
                    manifest: "Cargo.toml".into(),
                },
                ManifestLibrary {
                    name: "workspace-crate".into(),
                    version: Some("workspace:1".into()),
                    manifest: "Cargo.toml".into(),
                },
                ManifestLibrary {
                    name: "unpinned".into(),
                    version: None,
                    manifest: "Cargo.toml".into(),
                },
            ],
            evidence_refs: vec!["Cargo.toml".into(), "Cargo.lock".into()],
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
