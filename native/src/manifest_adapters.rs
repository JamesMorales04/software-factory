//! Shared committed-tree manifest adapter registry and knowledge inventory.
//!
//! Adapters are data (id, ecosystem, parser token, manifest/lockfile globs,
//! vendor paths, registries and trusted command templates). Planning,
//! dependency acquisition, knowledge inventory, project discovery and stack
//! detection all consume the same registry. Unknown or unsupported manifests
//! produce explicit generic evidence and never silently appear as "no
//! dependencies". Scans are bounded, deterministic and only read committed
//! Git objects when a base commit is supplied.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::OnceLock;

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::knowledge::{ManifestFile, ManifestLibrary, RepositoryInventory, VendorCacheEvidence};

pub const MANIFEST_INVENTORY_SCHEMA_VERSION: u32 = 1;
pub const MAX_SCANNED_MANIFESTS: usize = 512;
pub const MAX_INVENTORY_LIBRARIES: usize = 4096;
pub const MAX_MANIFEST_FILE_BYTES: usize = 1024 * 1024;
pub const MAX_TREE_ENTRIES: usize = 50_000;
pub const MAX_MANIFESTS: usize = 512;

const INVENTORY_PROVENANCE: &str = "committed-git-tree-manifest-adapters-v1";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ManifestAdapter {
    pub id: String,
    pub ecosystem: String,
    pub parser: String,
    /// Manifest basename globs. `*` matches any bounded sequence.
    pub manifest_files: Vec<String>,
    pub lockfiles: Vec<String>,
    pub vendor_paths: Vec<String>,
    pub registries: Vec<String>,
    /// Trusted Core-owned argv template. `{vendor}` and `{lockfile}` are
    /// substituted only with validated relative paths.
    pub fetch_command: Vec<String>,
    pub vendor_command: Vec<String>,
    pub program: String,
    pub kind: String,
    pub default_for_manifest: bool,
}

pub fn adapter_registry() -> &'static [ManifestAdapter] {
    static REGISTRY: OnceLock<Vec<ManifestAdapter>> = OnceLock::new();
    REGISTRY.get_or_init(build_registry)
}

#[allow(clippy::too_many_arguments)]
fn make_adapter(
    id: &str,
    ecosystem: &str,
    parser: &str,
    manifests: &[&str],
    lockfiles: &[&str],
    vendor_paths: &[&str],
    registries: &[&str],
    fetch: &[&str],
    vendor: &[&str],
    program: &str,
    kind: &str,
    default_for_manifest: bool,
) -> ManifestAdapter {
    ManifestAdapter {
        id: id.into(),
        ecosystem: ecosystem.into(),
        parser: parser.into(),
        manifest_files: manifests.iter().map(|value| (*value).to_owned()).collect(),
        lockfiles: lockfiles.iter().map(|value| (*value).to_owned()).collect(),
        vendor_paths: vendor_paths
            .iter()
            .map(|value| (*value).to_owned())
            .collect(),
        registries: registries.iter().map(|value| (*value).to_owned()).collect(),
        fetch_command: fetch.iter().map(|value| (*value).to_owned()).collect(),
        vendor_command: vendor.iter().map(|value| (*value).to_owned()).collect(),
        program: program.into(),
        kind: kind.into(),
        default_for_manifest,
    }
}

fn build_registry() -> Vec<ManifestAdapter> {
    let crates = [
        "registry+https://github.com/rust-lang/crates.io-index",
        "sparse+https://index.crates.io/",
    ];
    let npm = ["https://registry.npmjs.org/"];
    let pypi = [
        "https://pypi.org/simple/",
        "https://files.pythonhosted.org/",
    ];
    let go = ["https://proxy.golang.org/", "https://sum.golang.org/"];
    vec![
        make_adapter(
            "cargo",
            "rust",
            "cargo-toml",
            &["Cargo.toml"],
            &["Cargo.lock"],
            &["vendor"],
            &crates,
            &["cargo", "fetch", "--locked"],
            &["cargo", "vendor", "--locked", "{vendor}"],
            "cargo",
            "dependencies",
            true,
        ),
        make_adapter(
            "npm",
            "node",
            "package-json",
            &["package.json"],
            &["package-lock.json", "npm-shrinkwrap.json"],
            &["node_modules"],
            &npm,
            &["npm", "ci", "--ignore-scripts", "--no-audit", "--no-fund"],
            &[
                "npm",
                "install",
                "--ignore-scripts",
                "--no-audit",
                "--no-fund",
                "--prefix",
                "{vendor}",
            ],
            "npm",
            "dependencies",
            true,
        ),
        make_adapter(
            "pnpm",
            "node",
            "package-json",
            &["package.json"],
            &["pnpm-lock.yaml"],
            &["node_modules"],
            &npm,
            &["pnpm", "fetch", "--frozen-lockfile"],
            &[
                "pnpm",
                "install",
                "--frozen-lockfile",
                "--ignore-scripts",
                "--config.node-linker=hoisted",
                "--prefix",
                "{vendor}",
            ],
            "pnpm",
            "dependencies",
            false,
        ),
        make_adapter(
            "yarn",
            "node",
            "package-json",
            &["package.json"],
            &["yarn.lock"],
            &["node_modules"],
            &["https://registry.yarnpkg.com/"],
            &["yarn", "install", "--immutable", "--ignore-scripts"],
            &[
                "yarn",
                "install",
                "--immutable",
                "--ignore-scripts",
                "--modules-folder",
                "{vendor}",
            ],
            "yarn",
            "dependencies",
            false,
        ),
        make_adapter(
            "bun",
            "node",
            "package-json",
            &["package.json"],
            &["bun.lock", "bun.lockb"],
            &["node_modules"],
            &npm,
            &["bun", "install", "--frozen-lockfile", "--ignore-scripts"],
            &[
                "bun",
                "install",
                "--frozen-lockfile",
                "--ignore-scripts",
                "--cwd",
                "{vendor}",
            ],
            "bun",
            "dependencies",
            false,
        ),
        make_adapter(
            "python-uv",
            "python",
            "pyproject-toml",
            &["pyproject.toml"],
            &["uv.lock"],
            &[".venv", "vendor", "wheels"],
            &pypi,
            &["uv", "sync", "--frozen", "--no-install-project"],
            &[
                "uv",
                "export",
                "--frozen",
                "--output-file",
                "{vendor}/requirements.lock",
            ],
            "uv",
            "dependencies",
            false,
        ),
        make_adapter(
            "python-poetry",
            "python",
            "pyproject-toml",
            &["pyproject.toml"],
            &["poetry.lock"],
            &[".venv", "vendor", "wheels"],
            &pypi,
            &["poetry", "install", "--no-root", "--sync"],
            &[
                "poetry",
                "export",
                "--format",
                "requirements.txt",
                "--output",
                "{vendor}/requirements.txt",
            ],
            "poetry",
            "dependencies",
            false,
        ),
        make_adapter(
            "python-pip",
            "python",
            "pyproject-toml",
            &[
                "pyproject.toml",
                "requirements*.txt",
                "setup.py",
                "setup.cfg",
            ],
            &["Pipfile.lock"],
            &[".venv", "vendor", "wheels"],
            &pypi,
            &[
                "python3",
                "-m",
                "pip",
                "download",
                "--dest",
                "{vendor}",
                "-r",
                "{lockfile}",
            ],
            &[
                "python3",
                "-m",
                "pip",
                "install",
                "--no-index",
                "--find-links",
                "{vendor}",
                "--target",
                "{vendor}",
                "-r",
                "{lockfile}",
            ],
            "python3",
            "dependencies",
            true,
        ),
        make_adapter(
            "python-pipenv",
            "python",
            "pipfile-toml",
            &["Pipfile"],
            &["Pipfile.lock"],
            &[".venv", "vendor", "wheels"],
            &pypi,
            &["pipenv", "install", "--deploy", "--ignore-pipfile"],
            &["pipenv", "sync", "--deploy"],
            "pipenv",
            "dependencies",
            false,
        ),
        make_adapter(
            "go",
            "go",
            "go-mod",
            &["go.mod"],
            &["go.sum"],
            &["vendor"],
            &go,
            &["go", "mod", "download"],
            &["go", "mod", "vendor", "-o", "{vendor}"],
            "go",
            "dependencies",
            true,
        ),
        make_adapter(
            "nix",
            "nix",
            "nix-conventions",
            &["flake.nix", "devenv.nix", "devenv.yaml"],
            &["flake.lock", "devenv.lock"],
            &[],
            &[],
            &[],
            &[],
            "",
            "environment",
            true,
        ),
        make_adapter(
            "toolchain-config",
            "configuration",
            "discovery",
            &[
                "rust-toolchain.toml",
                "rust-toolchain",
                "global.json",
                "Dockerfile",
                "Containerfile",
                "compose.yaml",
                "compose.yml",
                "docker-compose.yml",
                "playwright.config.ts",
                "playwright.config.js",
                "playwright.config.mjs",
                "cypress.config.ts",
                "cypress.config.js",
            ],
            &[],
            &[],
            &[],
            &[],
            &[],
            "",
            "discovery",
            true,
        ),
        make_adapter(
            "generic",
            "unknown",
            "generic",
            &[
                "pom.xml",
                "build.gradle",
                "build.gradle.kts",
                "*.csproj",
                "*.fsproj",
                "*.vbproj",
                "*.sln",
                "composer.json",
                "composer.lock",
                "Gemfile",
                "Gemfile.lock",
                "*.gemspec",
                "mix.exs",
                "mix.lock",
                "pubspec.yaml",
                "pubspec.lock",
                "Package.swift",
                "CMakeLists.txt",
                "Cargo.toml.orig",
            ],
            &[],
            &[],
            &[],
            &[],
            &[],
            "",
            "unsupported",
            true,
        ),
    ]
}

pub fn adapter(id: &str) -> Option<&'static ManifestAdapter> {
    adapter_registry()
        .iter()
        .find(|adapter| adapter.id == id.to_ascii_lowercase())
}

pub fn is_known_adapter(id: &str) -> bool {
    adapter(id).is_some()
}

pub fn default_allowed_registries() -> Vec<String> {
    let mut values = BTreeSet::new();
    for adapter in adapter_registry() {
        for registry in &adapter.registries {
            values.insert(registry.clone());
        }
    }
    values.into_iter().collect()
}

pub fn adapter_registry_for(id: &str) -> &'static [String] {
    adapter(id)
        .map(|adapter| adapter.registries.as_slice())
        .unwrap_or(&[])
}

pub fn adapter_primary_program(id: &str) -> Option<&'static str> {
    adapter(id)
        .map(|adapter| adapter.program.as_str())
        .filter(|program| !program.is_empty())
}

/// Substitute trusted adapter command template placeholders with validated
/// relative values. No value from a model or config is ever executed.
pub type AdapterCommandSet = (Vec<String>, Vec<String>, Vec<String>);

pub fn adapter_commands(
    adapter_id: &str,
    lockfile_path: &str,
    vendor_path: &str,
) -> Result<AdapterCommandSet, String> {
    let adapter =
        adapter(adapter_id).ok_or_else(|| format!("unknown dependency adapter `{adapter_id}`"))?;
    if adapter.kind != "dependencies"
        || adapter.fetch_command.is_empty()
        || adapter.vendor_command.is_empty()
    {
        return Err(format!(
            "dependency adapter `{}` has no trusted acquisition command template",
            adapter.id
        ));
    }
    if !is_safe_relative_path(lockfile_path) || !is_safe_relative_path(vendor_path) {
        return Err("dependency command paths must be safe relative paths".into());
    }
    let substitute = |template: &[String]| {
        template
            .iter()
            .map(|token| {
                token
                    .replace("{lockfile}", lockfile_path)
                    .replace("{vendor}", vendor_path)
            })
            .collect::<Vec<_>>()
    };
    Ok((
        substitute(&adapter.fetch_command),
        substitute(&adapter.vendor_command),
        adapter.registries.clone(),
    ))
}

/// Build the trusted vendor command for a staging path by substituting the
/// adapter template directly (avoids colliding with a literal subcommand name).
pub fn adapter_vendor_command_with_vendor(
    adapter_id: &str,
    lockfile_path: &str,
    staging_vendor: &str,
) -> Result<Vec<String>, String> {
    let adapter =
        adapter(adapter_id).ok_or_else(|| format!("unknown dependency adapter `{adapter_id}`"))?;
    if adapter.vendor_command.is_empty() {
        return Err(format!(
            "dependency adapter `{adapter_id}` has no vendor command"
        ));
    }
    if !is_safe_relative_path(lockfile_path)
        || staging_vendor.is_empty()
        || staging_vendor.chars().any(char::is_control)
    {
        return Err("dependency command paths are invalid".into());
    }
    Ok(adapter
        .vendor_command
        .iter()
        .map(|token| {
            token
                .replace("{lockfile}", lockfile_path)
                .replace("{vendor}", staging_vendor)
        })
        .collect())
}

pub fn adapter_accepts_registry(adapter_id: &str, registry: &str) -> bool {
    adapter(adapter_id)
        .map(|adapter| {
            adapter
                .registries
                .iter()
                .any(|candidate| normalize_registry(candidate) == normalize_registry(registry))
        })
        .unwrap_or(false)
}

pub fn normalize_registry(value: &str) -> String {
    let value = value.trim();
    let value = value
        .strip_prefix("registry+")
        .or_else(|| value.strip_prefix("sparse+"))
        .unwrap_or(value);
    value.trim_end_matches('/').to_ascii_lowercase()
}

pub fn is_safe_relative_path(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 512
        && !value.starts_with('/')
        && !value.starts_with('\\')
        && !value.contains(':')
        && !value.contains('"')
        && !value.contains('\'')
        && value.chars().all(|character| !character.is_control())
        && value
            .split(['/', '\\'])
            .all(|part| !part.is_empty() && part != "." && part != "..")
}

fn matches_pattern(name: &str, pattern: &str) -> bool {
    let name = name.to_ascii_lowercase();
    let pattern = pattern.to_ascii_lowercase();
    if !pattern.contains('*') {
        return name == pattern;
    }
    let parts: Vec<&str> = pattern.split('*').collect();
    let mut rest = name.as_str();
    if let Some(first) = parts.first()
        && !first.is_empty()
    {
        if !rest.starts_with(first) {
            return false;
        }
        rest = &rest[first.len()..];
    }
    for (index, part) in parts.iter().enumerate().skip(1) {
        if part.is_empty() {
            continue;
        }
        if index == parts.len() - 1 {
            return rest.ends_with(part);
        }
        let Some(position) = rest.find(part) else {
            return false;
        };
        rest = &rest[position + part.len()..];
    }
    true
}

fn is_vendored_path(path: &str) -> bool {
    path.split('/')
        .any(|segment| matches!(segment, "vendor" | "node_modules" | ".venv" | "wheels"))
}

fn basename(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path)
}

fn parent_dir(path: &str) -> &str {
    path.rsplit_once('/')
        .map(|(parent, _)| parent)
        .unwrap_or("")
}

pub fn matches_adapter_manifest(adapter: &ManifestAdapter, path: &str) -> bool {
    let name = basename(path);
    adapter
        .manifest_files
        .iter()
        .any(|pattern| matches_pattern(name, pattern))
}

pub fn matches_adapter_lockfile(adapter: &ManifestAdapter, path: &str) -> bool {
    let name = basename(path);
    adapter
        .lockfiles
        .iter()
        .any(|pattern| matches_pattern(name, pattern))
}

/// Whether a committed path is a known manifest, lockfile or environment file.
pub fn is_manifest_path(path: &str) -> bool {
    let name = basename(path);
    let lower = name.to_ascii_lowercase();
    adapter_registry().iter().any(|adapter| {
        matches_adapter_manifest(adapter, path) || matches_adapter_lockfile(adapter, path)
    }) || is_generic_manifest_name(&lower)
}

fn is_generic_manifest_name(lower: &str) -> bool {
    lower.contains("manifest") && !lower.ends_with(".md") && !lower.contains("lockfile")
        || lower.ends_with(".lock")
        || lower.ends_with(".lockb")
        || lower.ends_with(".cargo-checksum.json")
}

fn has_lockfile_near(
    contents: &BTreeMap<String, String>,
    manifest_path: &str,
    lockfile: &str,
) -> Option<usize> {
    let mut directory = parent_dir(manifest_path);
    let mut distance = 0usize;
    loop {
        let candidate = if directory.is_empty() {
            lockfile.to_owned()
        } else {
            format!("{directory}/{lockfile}")
        };
        if contents.contains_key(&candidate) {
            return Some(distance);
        }
        if directory.is_empty() {
            return None;
        }
        directory = parent_dir(directory);
        distance += 1;
    }
}

fn select_manifest_adapter(
    contents: &BTreeMap<String, String>,
    path: &str,
) -> Option<&'static ManifestAdapter> {
    let name = basename(path);
    let mut best: Option<(i32, usize, &'static ManifestAdapter)> = None;
    for (order, adapter) in adapter_registry().iter().enumerate() {
        if adapter.kind == "unsupported" {
            continue;
        }
        if !matches_adapter_manifest(adapter, path) {
            continue;
        }
        let mut score = 0i32;
        let mut nearest = usize::MAX;
        for lockfile in &adapter.lockfiles {
            for candidate in lockfile.split('*') {
                let _ = candidate;
            }
            if matches_pattern(name, lockfile) {
                score += 1200;
                nearest = 0;
                continue;
            }
            if lockfile.contains('*') {
                continue;
            }
            if let Some(distance) = has_lockfile_near(contents, path, lockfile) {
                score += 1000 - (distance as i32 * 10).min(500);
                nearest = nearest.min(distance);
            }
        }
        if adapter.default_for_manifest {
            score += 10;
        }
        let better = match best {
            None => true,
            Some((best_score, best_distance, _)) => {
                score > best_score || (score == best_score && nearest < best_distance)
            }
        };
        if better {
            best = Some((score, nearest, adapter));
        }
        let _ = order;
    }
    best.map(|(_, _, adapter)| adapter)
}

fn select_unsupported_adapter(path: &str) -> Option<&'static ManifestAdapter> {
    let generic = adapter("generic")?;
    if matches_adapter_manifest(generic, path) {
        return Some(generic);
    }
    let lower = basename(path).to_ascii_lowercase();
    if is_generic_manifest_name(&lower)
        && !adapter_registry().iter().any(|adapter| {
            matches_adapter_manifest(adapter, path) || matches_adapter_lockfile(adapter, path)
        })
    {
        return Some(generic);
    }
    None
}

fn select_lockfile_adapter(
    contents: &BTreeMap<String, String>,
    path: &str,
) -> Option<&'static ManifestAdapter> {
    let mut candidates = adapter_registry()
        .iter()
        .filter(|adapter| matches_adapter_lockfile(adapter, path))
        .collect::<Vec<_>>();
    if candidates.len() <= 1 {
        return candidates.pop();
    }
    let parent = parent_dir(path);
    // Prefer the adapter whose manifest exists in this directory, then the
    // nearest ancestor manifest.
    candidates.sort_by_key(|adapter| {
        let mut key = (usize::MAX, adapter.id.as_str());
        for manifest in &adapter.manifest_files {
            if manifest.contains('*') {
                if contents.keys().any(|candidate| {
                    parent_dir(candidate) == parent
                        && matches_pattern(basename(candidate), manifest)
                }) {
                    key = (0, adapter.id.as_str());
                }
                continue;
            }
            let candidate = if parent.is_empty() {
                manifest.clone()
            } else {
                format!("{parent}/{manifest}")
            };
            if contents.contains_key(&candidate) {
                key = (0, adapter.id.as_str());
            }
        }
        key
    });
    candidates.into_iter().next()
}

#[derive(Debug, Clone)]
pub struct ScannedTree {
    pub contents: BTreeMap<String, String>,
    pub inventory: RepositoryInventory,
    pub all_paths: Vec<String>,
    pub truncated: bool,
    pub skipped_entries: usize,
}

fn sha256_hex(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    digest.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn exact_version(value: &str) -> bool {
    let value = value.trim();
    if value.is_empty() || value.len() > 128 {
        return false;
    }
    let value = value.strip_prefix('=').unwrap_or(value);
    let value = value.trim();
    if value.is_empty()
        || value.contains('*')
        || value.contains('^')
        || value.contains('~')
        || value.contains('>')
        || value.contains('<')
        || value.contains(',')
        || value.contains('|')
        || value.contains(' ')
        || value.contains('x')
        || value.contains('X')
        || value.contains("workspace")
        || value.eq_ignore_ascii_case("latest")
        || value.contains("://")
    {
        return false;
    }
    let mut digit_groups = 0usize;
    for group in value.split(['.', '-', '+']) {
        if !group.is_empty() && group.chars().all(|character| character.is_ascii_digit()) {
            digit_groups += 1;
        }
    }
    digit_groups >= 2 && value.chars().next().is_some_and(|c| c.is_ascii_digit())
}

fn pinned_for_adapter(adapter_id: &str, constraint: &str) -> bool {
    let constraint = constraint.trim();
    if constraint.is_empty() {
        return false;
    }
    match adapter_id {
        "python-pip" | "python-poetry" | "python-uv" | "python-pipenv" => {
            if let Some(bare) = constraint
                .strip_prefix("===")
                .or_else(|| constraint.strip_prefix("=="))
            {
                exact_version(bare) && !bare.contains('*')
            } else {
                exact_version(constraint)
            }
        }
        "go" => {
            constraint.starts_with('v')
                && constraint.split('.').count() >= 3
                && exact_version(constraint.trim_start_matches('v'))
        }
        "cargo" => {
            if constraint.starts_with('=') {
                return exact_version(constraint);
            }
            let parts = constraint.split('.').count();
            !constraint.starts_with(['^', '~', '>', '<'])
                && !constraint.contains('*')
                && !constraint.eq_ignore_ascii_case("workspace")
                && !constraint.eq_ignore_ascii_case("latest")
                && parts >= 3
                && exact_version(constraint)
        }
        _ => {
            !constraint.starts_with(['^', '~', '>', '<'])
                && !constraint.contains('*')
                && !constraint.eq_ignore_ascii_case("workspace")
                && !constraint.eq_ignore_ascii_case("latest")
                && exact_version(constraint)
        }
    }
}

pub fn constraint_pinned(adapter_id: &str, constraint: &str) -> bool {
    pinned_for_adapter(adapter_id, constraint)
}

fn strip_comment(line: &str) -> &str {
    let mut quote: Option<char> = None;
    let mut escaped = false;
    for (index, character) in line.char_indices() {
        if escaped {
            escaped = false;
            continue;
        }
        if character == '\\' && quote == Some('"') {
            escaped = true;
            continue;
        }
        match quote {
            Some(active) if character == active => quote = None,
            Some(_) => {}
            None if character == '"' || character == '\'' => quote = Some(character),
            None if character == '#' => return &line[..index],
            None => {}
        }
    }
    line
}

fn parse_toml_string(value: &str) -> Option<String> {
    let value = value.trim();
    let quote = value.chars().next()?;
    if quote != '"' && quote != '\'' {
        return None;
    }
    if value.len() < 2 {
        return None;
    }
    let end = if quote == '"' {
        value[1..].find('"').map(|index| index + 1)?
    } else {
        value[1..].find('\'').map(|index| index + 1)?
    };
    Some(value[1..end].to_string())
}

fn parse_toml_inline_table(value: &str) -> BTreeMap<String, String> {
    let mut fields = BTreeMap::new();
    let inner = value
        .trim()
        .strip_prefix('{')
        .and_then(|value| value.strip_suffix('}'))
        .unwrap_or(value);
    for part in inner.split(',') {
        let Some((key, raw)) = part.split_once('=') else {
            continue;
        };
        let key = key.trim();
        let raw = raw.trim();
        if let Some(string) = parse_toml_string(raw) {
            fields.insert(key.to_owned(), string);
        } else if raw == "true" || raw == "false" {
            fields.insert(key.to_owned(), raw.to_owned());
        }
    }
    fields
}

fn dependency_section(section: &str) -> Option<(String, Option<String>)> {
    let section = section.trim();
    for prefix in ["workspace.", ""] {
        for name in ["dependencies", "dev-dependencies", "build-dependencies"] {
            let base = format!("{prefix}{name}");
            if section == base {
                return Some((base, None));
            }
            if let Some(table) = section.strip_prefix(&format!("{base}."))
                && !table.is_empty()
            {
                return Some((base, Some(table.to_owned())));
            }
        }
    }
    if section.starts_with("target.")
        && let Some((_, rest)) = section.split_once(".dependencies")
    {
        let _ = rest;
    }
    for suffix in [".dependencies", ".dev-dependencies", ".build-dependencies"] {
        if let Some(stripped) = section.strip_suffix(suffix)
            && stripped.starts_with("target.")
        {
            return Some((section.to_owned(), None));
        }
    }
    None
}

fn push_library(
    libraries: &mut Vec<ManifestLibrary>,
    adapter_id: &str,
    manifest: &str,
    section: &str,
    name: &str,
    constraint: Option<String>,
    provenance: &str,
) {
    let name = name.trim().trim_matches('"').trim_matches('\'').trim();
    if name.is_empty() || name.len() > 200 {
        return;
    }
    let constraint = constraint
        .map(|value| value.trim().to_owned())
        .filter(|value| !value.is_empty());
    let version_constraint = constraint.clone().unwrap_or_default();
    let pinned = pinned_for_adapter(adapter_id, &version_constraint);
    libraries.push(ManifestLibrary {
        name: name.to_owned(),
        version: constraint,
        version_constraint,
        pinned,
        adapter: adapter_id.to_owned(),
        ecosystem: adapter(adapter_id)
            .map(|adapter| adapter.ecosystem.clone())
            .unwrap_or_else(|| "unknown".into()),
        manifest: manifest.to_owned(),
        section: section.to_owned(),
        provenance: provenance.to_owned(),
        evidence_ref: manifest.to_owned(),
        occurrences: 1,
    });
}

fn parse_cargo_manifest(
    contents: &str,
    manifest: &str,
    adapter_id: &str,
    provenance: &str,
) -> Vec<ManifestLibrary> {
    let mut libraries = Vec::new();
    let mut current_section = String::new();
    let mut table_dep: Option<(String, String, Option<String>)> = None;
    let flush_table = |table_dep: &mut Option<(String, String, Option<String>)>,
                       libraries: &mut Vec<ManifestLibrary>| {
        if let Some((section, name, version)) = table_dep.take() {
            push_library(
                libraries, adapter_id, manifest, &section, &name, version, provenance,
            );
        }
    };
    for raw in contents.lines() {
        let line = strip_comment(raw).trim();
        if line.is_empty() {
            continue;
        }
        if line.starts_with('[') && line.ends_with(']') {
            flush_table(&mut table_dep, &mut libraries);
            current_section = line
                .trim_start_matches('[')
                .trim_end_matches(']')
                .trim()
                .to_owned();
            if let Some((section, Some(table_name))) = dependency_section(&current_section) {
                table_dep = Some((section, table_name, None));
            }
            continue;
        }
        if let Some((section, name, version)) = table_dep.as_mut() {
            let Some((key, value)) = line.split_once('=') else {
                continue;
            };
            let value = value.trim();
            match key.trim() {
                "version" => *version = parse_toml_string(value),
                "git" => {
                    *version = Some(format!(
                        "git:{}",
                        parse_toml_string(value).unwrap_or_default()
                    ))
                }
                "path" => {
                    *version = Some(format!(
                        "path:{}",
                        parse_toml_string(value).unwrap_or_default()
                    ))
                }
                "workspace" if value == "true" => *version = Some("workspace".into()),
                _ => {}
            }
            let _ = (section, name);
            continue;
        }
        let Some((section, _)) = dependency_section(&current_section) else {
            continue;
        };
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        let name = key.trim().trim_matches('"');
        let value = value.trim();
        let constraint = if value.starts_with('"') || value.starts_with('\'') {
            parse_toml_string(value)
        } else if value.starts_with('{') {
            let table = parse_toml_inline_table(value);
            table
                .get("version")
                .cloned()
                .or_else(|| table.get("workspace").map(|_| "workspace".to_owned()))
                .or_else(|| table.get("git").map(|value| format!("git:{value}")))
                .or_else(|| table.get("path").map(|value| format!("path:{value}")))
        } else {
            None
        };
        push_library(
            &mut libraries,
            adapter_id,
            manifest,
            &section,
            name,
            constraint,
            provenance,
        );
    }
    flush_table(&mut table_dep, &mut libraries);
    libraries
}

fn parse_package_json(
    contents: &str,
    manifest: &str,
    adapter_id: &str,
    provenance: &str,
) -> Vec<ManifestLibrary> {
    let Ok(value) = serde_json::from_str::<serde_json::Value>(contents) else {
        return Vec::new();
    };
    let mut libraries = Vec::new();
    for section in [
        "dependencies",
        "devDependencies",
        "peerDependencies",
        "optionalDependencies",
    ] {
        let Some(object) = value.get(section).and_then(serde_json::Value::as_object) else {
            continue;
        };
        for (name, version) in object {
            let constraint = version
                .as_str()
                .map(str::trim)
                .filter(|value| !value.is_empty())
                .map(str::to_owned);
            push_library(
                &mut libraries,
                adapter_id,
                manifest,
                section,
                name,
                constraint,
                provenance,
            );
        }
    }
    libraries
}

fn pep508_parts(value: &str) -> Option<(String, Option<String>)> {
    let value = value.trim().trim_matches('"').trim_matches('\'');
    if value.is_empty() || value.starts_with('-') || value.starts_with('#') {
        return None;
    }
    let end = value
        .find(|character: char| {
            !(character.is_ascii_alphanumeric() || matches!(character, '_' | '-' | '.'))
        })
        .unwrap_or(value.len());
    let name = &value[..end];
    if name.is_empty() {
        return None;
    }
    let mut rest = value[end..].trim();
    if rest.starts_with('[')
        && let Some(close) = rest.find(']')
    {
        rest = rest[close + 1..].trim();
    }
    if let Some(stripped) = rest.strip_prefix('@') {
        return Some((name.to_owned(), Some(stripped.trim().to_owned())));
    }
    let constraint = if rest.is_empty() {
        None
    } else {
        let without_marker = rest.split(';').next().unwrap_or(rest).trim();
        let start = without_marker.find(['<', '>', '=', '!', '~']).unwrap_or(0);
        let value = without_marker[start..].trim();
        (!value.is_empty()).then(|| value.split_whitespace().collect::<String>())
    };
    Some((name.to_owned(), constraint))
}

fn collect_quoted_strings(text: &str) -> Vec<String> {
    let mut values = Vec::new();
    let mut quote: Option<char> = None;
    let mut current = String::new();
    let mut escaped = false;
    for character in text.chars() {
        if let Some(active) = quote {
            if escaped {
                current.push(character);
                escaped = false;
            } else if character == '\\' && active == '"' {
                escaped = true;
            } else if character == active {
                values.push(std::mem::take(&mut current));
                quote = None;
            } else {
                current.push(character);
            }
        } else if character == '"' || character == '\'' {
            quote = Some(character);
            current.clear();
        } else if character == '#' {
            // Comments are stripped outside strings by callers.
        }
    }
    values
}

fn parse_pyproject(
    contents: &str,
    manifest: &str,
    adapter_id: &str,
    provenance: &str,
) -> Vec<ManifestLibrary> {
    let mut libraries = Vec::new();
    let lines = contents.lines().collect::<Vec<_>>();
    let mut section = String::new();
    let mut index = 0usize;
    while index < lines.len() {
        let raw = strip_comment(lines[index]);
        let line = raw.trim();
        if line.is_empty() {
            index += 1;
            continue;
        }
        if line.starts_with('[') && line.ends_with(']') {
            section = line
                .trim_start_matches('[')
                .trim_end_matches(']')
                .trim()
                .to_owned();
            index += 1;
            continue;
        }
        // Multi-line array assignment for PEP 621 dependencies, optional
        // dependencies and dependency-groups.
        if let Some((key, value)) = line.split_once('=')
            && value.trim().starts_with('[')
        {
            let mut collected = value.trim().to_owned();
            while !collected.contains(']') && index + 1 < lines.len() {
                index += 1;
                collected.push('\n');
                collected.push_str(lines[index]);
            }
            if section == "project" && key.trim() == "dependencies" {
                for entry in collect_quoted_strings(&collected) {
                    if let Some((name, constraint)) = pep508_parts(&entry) {
                        push_library(
                            &mut libraries,
                            adapter_id,
                            manifest,
                            "project.dependencies",
                            &name,
                            constraint,
                            provenance,
                        );
                    }
                }
            } else if section == "project.optional-dependencies" || section == "dependency-groups" {
                let section_name = format!("{section}.{}", key.trim());
                for entry in collect_quoted_strings(&collected) {
                    if let Some((name, constraint)) = pep508_parts(&entry) {
                        push_library(
                            &mut libraries,
                            adapter_id,
                            manifest,
                            &section_name,
                            &name,
                            constraint,
                            provenance,
                        );
                    }
                }
            }
            index += 1;
            continue;
        }
        if section == "project"
            && let Some((key, value)) = line.split_once('=')
            && key.trim() == "dependencies"
        {
            for entry in collect_quoted_strings(value) {
                if let Some((name, constraint)) = pep508_parts(&entry) {
                    push_library(
                        &mut libraries,
                        adapter_id,
                        manifest,
                        "project.dependencies",
                        &name,
                        constraint,
                        provenance,
                    );
                }
            }
            index += 1;
            continue;
        }
        if (section == "tool.poetry.dependencies"
            || section == "tool.poetry.dev-dependencies"
            || (section.starts_with("tool.poetry.group.") && section.ends_with(".dependencies")))
            && let Some((key, value)) = line.split_once('=')
        {
            let name = key.trim().trim_matches('"');
            if !name.eq_ignore_ascii_case("python") {
                let value = value.trim();
                let constraint = if value.starts_with('{') {
                    parse_toml_inline_table(value).get("version").cloned()
                } else {
                    parse_toml_string(value)
                };
                push_library(
                    &mut libraries,
                    adapter_id,
                    manifest,
                    &section,
                    name,
                    constraint,
                    provenance,
                );
            }
        }
        index += 1;
    }
    libraries
}

fn parse_requirements(
    contents: &str,
    manifest: &str,
    adapter_id: &str,
    provenance: &str,
) -> Vec<ManifestLibrary> {
    let mut libraries = Vec::new();
    let mut section = "requirements";
    for raw in contents.lines() {
        let line = strip_comment(raw).trim();
        if line.is_empty() {
            continue;
        }
        if line.starts_with('-') {
            if let Some(rest) = line
                .strip_prefix("--requirement")
                .or_else(|| line.strip_prefix("-r"))
            {
                let _ = rest;
            }
            continue;
        }
        if line.ends_with('\\') {
            continue;
        }
        for part in line.split("--hash") {
            let part = part.trim();
            if part.is_empty() {
                continue;
            }
            if let Some((name, constraint)) = pep508_parts(part) {
                push_library(
                    &mut libraries,
                    adapter_id,
                    manifest,
                    section,
                    &name,
                    constraint,
                    provenance,
                );
            }
        }
        section = "requirements";
    }
    libraries
}

fn parse_pipfile(
    contents: &str,
    manifest: &str,
    adapter_id: &str,
    provenance: &str,
) -> Vec<ManifestLibrary> {
    let mut libraries = Vec::new();
    let mut section = String::new();
    for raw in contents.lines() {
        let line = strip_comment(raw).trim();
        if line.is_empty() {
            continue;
        }
        if line.starts_with('[') && line.ends_with(']') {
            section = line
                .trim_start_matches('[')
                .trim_end_matches(']')
                .trim()
                .to_owned();
            continue;
        }
        if section != "packages" && section != "dev-packages" {
            continue;
        }
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        let value = value.trim();
        let mut table = parse_toml_inline_table(value);
        let constraint = if let Some(version) = table.remove("version") {
            Some(version)
        } else if let Some(git) = table.remove("git") {
            Some(format!("git:{git}"))
        } else {
            parse_toml_string(value)
        };
        let name = key.trim().trim_matches('"');
        push_library(
            &mut libraries,
            adapter_id,
            manifest,
            &section,
            name,
            constraint,
            provenance,
        );
    }
    libraries
}

fn parse_go_mod(
    contents: &str,
    manifest: &str,
    adapter_id: &str,
    provenance: &str,
) -> Vec<ManifestLibrary> {
    let mut libraries = Vec::new();
    let mut in_require = false;
    for raw in contents.lines() {
        let line = raw.split("//").next().unwrap_or(raw).trim();
        if line.is_empty() {
            continue;
        }
        if line == "require (" || line == "require(" {
            in_require = true;
            continue;
        }
        if in_require && line == ")" {
            in_require = false;
            continue;
        }
        let body = if let Some(rest) = line.strip_prefix("require ") {
            rest.trim()
        } else if in_require {
            line
        } else {
            continue;
        };
        let mut parts = body.split_whitespace();
        let Some(name) = parts.next() else {
            continue;
        };
        let Some(version) = parts.next() else {
            continue;
        };
        push_library(
            &mut libraries,
            adapter_id,
            manifest,
            "require",
            name,
            Some(version.to_owned()),
            provenance,
        );
    }
    libraries
}

fn parse_nix_conventions(
    contents: &str,
    manifest: &str,
    adapter_id: &str,
    provenance: &str,
) -> Vec<ManifestLibrary> {
    if !manifest.ends_with("flake.lock") {
        return Vec::new();
    }
    let Ok(value) = serde_json::from_str::<serde_json::Value>(contents) else {
        return Vec::new();
    };
    let mut libraries = Vec::new();
    let Some(nodes) = value.get("nodes").and_then(serde_json::Value::as_object) else {
        return libraries;
    };
    for (name, node) in nodes {
        if name == "root" {
            continue;
        }
        let locked = node.get("locked");
        let revision = locked
            .and_then(|locked| locked.get("rev").or_else(|| locked.get("narHash")))
            .and_then(serde_json::Value::as_str)
            .or_else(|| {
                node.get("locked")
                    .and_then(|locked| locked.get("lastModified"))
                    .map(|_| "locked")
            });
        if let Some(revision) = revision {
            let before = libraries.len();
            push_library(
                &mut libraries,
                adapter_id,
                manifest,
                "flake-lock",
                name,
                Some(revision.to_owned()),
                provenance,
            );
            if libraries.len() > before
                && let Some(entry) = libraries.last_mut()
            {
                entry.pinned = true;
            }
        }
    }
    libraries
}

fn parse_toml_lock_packages(
    contents: &str,
    manifest: &str,
    adapter_id: &str,
    provenance: &str,
) -> Vec<ManifestLibrary> {
    let mut libraries = Vec::new();
    let mut in_package = false;
    let mut name: Option<String> = None;
    let mut version: Option<String> = None;
    let flush = |name: &mut Option<String>,
                 version: &mut Option<String>,
                 libraries: &mut Vec<ManifestLibrary>| {
        if let (Some(name), Some(version)) = (name.take(), version.take()) {
            let before = libraries.len();
            push_library(
                libraries,
                adapter_id,
                manifest,
                "lockfile",
                &name,
                Some(version),
                provenance,
            );
            if libraries.len() > before
                && let Some(entry) = libraries.last_mut()
            {
                entry.pinned = true;
            }
        }
    };
    for raw in contents.lines() {
        let line = strip_comment(raw).trim();
        if line == "[[package]]" {
            flush(&mut name, &mut version, &mut libraries);
            in_package = true;
            continue;
        }
        if line.starts_with('[') {
            flush(&mut name, &mut version, &mut libraries);
            in_package = false;
            continue;
        }
        if !in_package {
            continue;
        }
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        match key.trim() {
            "name" => name = parse_toml_string(value.trim()),
            "version" => version = parse_toml_string(value.trim()),
            _ => {}
        }
    }
    flush(&mut name, &mut version, &mut libraries);
    libraries
}

fn parse_pipfile_lock(
    contents: &str,
    manifest: &str,
    adapter_id: &str,
    provenance: &str,
) -> Vec<ManifestLibrary> {
    let Ok(value) = serde_json::from_str::<serde_json::Value>(contents) else {
        return Vec::new();
    };
    let mut libraries = Vec::new();
    for section in ["default", "develop"] {
        let Some(packages) = value.get(section).and_then(serde_json::Value::as_object) else {
            continue;
        };
        for (name, entry) in packages {
            let constraint = entry
                .get("version")
                .and_then(serde_json::Value::as_str)
                .map(str::to_owned);
            push_library(
                &mut libraries,
                adapter_id,
                manifest,
                section,
                name,
                constraint,
                provenance,
            );
        }
    }
    libraries
}

fn parse_package_lock(
    contents: &str,
    manifest: &str,
    adapter_id: &str,
    provenance: &str,
) -> Vec<ManifestLibrary> {
    let Ok(value) = serde_json::from_str::<serde_json::Value>(contents) else {
        return Vec::new();
    };
    let mut libraries = Vec::new();
    if let Some(packages) = value.get("packages").and_then(serde_json::Value::as_object) {
        for (path, entry) in packages {
            let Some(name) = path
                .rsplit_once("node_modules/")
                .map(|(_, name)| name)
                .filter(|name| !name.is_empty())
            else {
                continue;
            };
            let Some(version) = entry.get("version").and_then(serde_json::Value::as_str) else {
                continue;
            };
            push_library(
                &mut libraries,
                adapter_id,
                manifest,
                "lockfile",
                name,
                Some(version.to_owned()),
                provenance,
            );
        }
    } else if let Some(dependencies) = value
        .get("dependencies")
        .and_then(serde_json::Value::as_object)
    {
        for (name, entry) in dependencies {
            let Some(version) = entry.get("version").and_then(serde_json::Value::as_str) else {
                continue;
            };
            push_library(
                &mut libraries,
                adapter_id,
                manifest,
                "lockfile",
                name,
                Some(version.to_owned()),
                provenance,
            );
        }
    }
    libraries
}

fn effective_parser<'a>(parser: &'a str, manifest: &str) -> &'a str {
    let name = basename(manifest).to_ascii_lowercase();
    if parser == "pyproject-toml" && name != "pyproject.toml" && name != "pipfile" {
        if name.starts_with("requirements") && name.ends_with(".txt") {
            return "requirements";
        }
        if name == "setup.cfg" || name == "setup.py" {
            return "requirements";
        }
    }
    parser
}

fn parse_manifest_contents(
    adapter_id: &str,
    parser: &str,
    contents: &str,
    manifest: &str,
    provenance: &str,
) -> Vec<ManifestLibrary> {
    let parser = effective_parser(parser, manifest);
    match parser {
        "cargo-toml" => parse_cargo_manifest(contents, manifest, adapter_id, provenance),
        "package-json" => parse_package_json(contents, manifest, adapter_id, provenance),
        "pyproject-toml" => parse_pyproject(contents, manifest, adapter_id, provenance),
        "requirements" => parse_requirements(contents, manifest, adapter_id, provenance),
        "pipfile-toml" | "pipfile" => parse_pipfile(contents, manifest, adapter_id, provenance),
        "go-mod" => parse_go_mod(contents, manifest, adapter_id, provenance),
        "nix-conventions" | "nix-flake-lock" => {
            parse_nix_conventions(contents, manifest, adapter_id, provenance)
        }
        "generic" | "unsupported" => Vec::new(),
        other => {
            // Unknown parser token: return no libraries, and the caller records
            // the manifest as unsupported evidence rather than no dependencies.
            let _ = other;
            Vec::new()
        }
    }
}

/// Parse packages from one manifest or lockfile body using the shared adapter
/// parser. Used by the broker evidence producer so evidence is adapter-driven.
pub fn parse_file_libraries(
    adapter_id: &str,
    contents: &str,
    path: &str,
    provenance: &str,
) -> Vec<ManifestLibrary> {
    let Some(adapter_def) = adapter(adapter_id) else {
        return Vec::new();
    };
    if matches_adapter_manifest(adapter_def, path) {
        let libraries =
            parse_manifest_contents(adapter_id, &adapter_def.parser, contents, path, provenance);
        if !libraries.is_empty() || adapter_def.kind == "environment" {
            return libraries;
        }
    }
    parse_lockfile_contents(adapter_id, contents, path, provenance)
}

fn parse_lockfile_contents(
    adapter_id: &str,
    contents: &str,
    manifest: &str,
    provenance: &str,
) -> Vec<ManifestLibrary> {
    let name = basename(manifest).to_ascii_lowercase();
    let adapter_parser = adapter(adapter_id)
        .map(|adapter| adapter.parser.as_str())
        .unwrap_or("");
    match name.as_str() {
        "cargo.lock" => parse_toml_lock_packages(contents, manifest, adapter_id, provenance),
        "uv.lock" | "poetry.lock" => {
            parse_toml_lock_packages(contents, manifest, adapter_id, provenance)
        }
        "pipfile.lock" => {
            let owner = if adapter_id.starts_with("python") {
                adapter_id
            } else {
                "python-pip"
            };
            parse_pipfile_lock(contents, manifest, owner, provenance)
        }
        "package-lock.json" | "npm-shrinkwrap.json" => {
            let owner = if adapter_id.starts_with("npm") {
                adapter_id
            } else {
                "npm"
            };
            parse_package_lock(contents, manifest, owner, provenance)
        }
        "flake.lock" if adapter_parser == "nix-conventions" => {
            parse_nix_conventions(contents, manifest, adapter_id, provenance)
        }
        _ => Vec::new(),
    }
}

/// Build a deterministic bounded inventory from already-read manifest and
/// environment file contents. `all_paths` supplies committed tree paths for
/// vendor-cache evidence detection; when empty, `contents` keys are used.
pub fn scan_tree_contents(
    contents: &BTreeMap<String, String>,
    all_paths: &[String],
    provenance: &str,
) -> RepositoryInventory {
    let mut files = Vec::new();
    let mut libraries = Vec::new();
    let mut manifests = Vec::new();
    let mut adapters_used = BTreeSet::new();
    let mut unsupported_manifests = Vec::new();
    let mut skipped_entries = 0usize;
    let mut truncated = false;

    let mut paths = contents.keys().cloned().collect::<Vec<_>>();
    paths.sort();
    let mut considered = 0usize;
    for path in paths {
        let Some(content) = contents.get(&path) else {
            continue;
        };
        if is_vendored_path(&path) {
            continue;
        }
        if considered >= MAX_SCANNED_MANIFESTS {
            truncated = true;
            skipped_entries += 1;
            continue;
        }
        let Some((kind, adapter)) = (if let Some(adapter) = select_manifest_adapter(contents, &path)
        {
            Some(("manifest", adapter))
        } else if let Some(adapter) = select_lockfile_adapter(contents, &path) {
            Some(("lockfile", adapter))
        } else {
            select_unsupported_adapter(&path).map(|adapter| ("unsupported", adapter))
        }) else {
            continue;
        };
        considered += 1;
        manifests.push(path.clone());
        adapters_used.insert(adapter.id.clone());
        let sha256 = sha256_hex(content.as_bytes());
        files.push(ManifestFile {
            path: path.clone(),
            adapter: adapter.id.clone(),
            ecosystem: adapter.ecosystem.clone(),
            kind: kind.to_owned(),
            sha256,
            provenance: provenance.to_owned(),
        });
        if adapter.kind == "environment" {
            let parsed =
                parse_manifest_contents(&adapter.id, &adapter.parser, content, &path, provenance);
            if libraries.len() + parsed.len() > MAX_INVENTORY_LIBRARIES {
                let room = MAX_INVENTORY_LIBRARIES.saturating_sub(libraries.len());
                libraries.extend(parsed.into_iter().take(room));
                truncated = true;
                skipped_entries += 1;
            } else {
                libraries.extend(parsed);
            }
            continue;
        }
        if kind == "lockfile" {
            let parsed = parse_lockfile_contents(&adapter.id, content, &path, provenance);
            if libraries.len() + parsed.len() > MAX_INVENTORY_LIBRARIES {
                let room = MAX_INVENTORY_LIBRARIES.saturating_sub(libraries.len());
                libraries.extend(parsed.into_iter().take(room));
                truncated = true;
                skipped_entries += 1;
            } else {
                libraries.extend(parsed);
            }
            continue;
        }
        if adapter.kind == "discovery" {
            continue;
        }
        if kind == "unsupported" || adapter.parser == "generic" {
            unsupported_manifests.push(path.clone());
            continue;
        }
        if !is_known_parser(&adapter.parser) {
            unsupported_manifests.push(path.clone());
            continue;
        }
        let parsed =
            parse_manifest_contents(&adapter.id, &adapter.parser, content, &path, provenance);
        if libraries.len() + parsed.len() > MAX_INVENTORY_LIBRARIES {
            let room = MAX_INVENTORY_LIBRARIES.saturating_sub(libraries.len());
            libraries.extend(parsed.into_iter().take(room));
            truncated = true;
            skipped_entries += 1;
        } else {
            libraries.extend(parsed);
        }
    }

    // Deterministic merge of exact duplicate rows: never drop a duplicate
    // silently; retain an explicit occurrence count.
    libraries.sort_by(|left, right| {
        (
            left.name.to_ascii_lowercase(),
            left.adapter.as_str(),
            left.manifest.as_str(),
            left.section.as_str(),
            left.version_constraint.as_str(),
        )
            .cmp(&(
                right.name.to_ascii_lowercase(),
                right.adapter.as_str(),
                right.manifest.as_str(),
                right.section.as_str(),
                right.version_constraint.as_str(),
            ))
    });
    let mut merged: Vec<ManifestLibrary> = Vec::with_capacity(libraries.len());
    for library in libraries {
        if let Some(last) = merged.last_mut()
            && last.name.eq_ignore_ascii_case(&library.name)
            && last.adapter == library.adapter
            && last.manifest == library.manifest
            && last.section == library.section
            && last.version_constraint == library.version_constraint
        {
            last.occurrences = last.occurrences.saturating_add(library.occurrences);
            continue;
        }
        merged.push(library);
    }

    let known_paths = if all_paths.is_empty() {
        contents.keys().cloned().collect::<Vec<_>>()
    } else {
        all_paths.to_vec()
    };
    let mut vendor_cache = Vec::new();
    for adapter in adapter_registry() {
        if adapter.kind != "dependencies" {
            continue;
        }
        for vendor_path in &adapter.vendor_paths {
            let prefix = format!("{}/", vendor_path.trim_end_matches('/'));
            let committed = known_paths
                .iter()
                .any(|path| path == vendor_path || path.starts_with(&prefix));
            vendor_cache.push(VendorCacheEvidence {
                adapter: adapter.id.clone(),
                path: vendor_path.clone(),
                committed,
            });
        }
    }
    manifests.sort();
    manifests.dedup();
    adapters_used.retain(|adapter| adapter != "generic" || !manifests.is_empty());
    let evidence_refs = manifests.clone();
    RepositoryInventory {
        manifests,
        libraries: merged,
        evidence_refs,
        adapters: adapters_used.into_iter().collect(),
        manifest_records: files,
        unsupported_manifests,
        vendor_cache,
        truncated,
        skipped_entries,
        provenance: provenance.to_owned(),
    }
}

fn is_known_parser(parser: &str) -> bool {
    matches!(
        parser,
        "cargo-toml"
            | "package-json"
            | "pyproject-toml"
            | "requirements"
            | "pipfile-toml"
            | "pipfile"
            | "go-mod"
            | "nix-conventions"
    )
}

pub fn scan_contents(contents: &BTreeMap<String, String>) -> RepositoryInventory {
    scan_tree_contents(contents, &[], INVENTORY_PROVENANCE)
}

fn run_git(repository: &Path, args: &[&str]) -> Result<Vec<u8>, String> {
    let output = Command::new("git")
        .args(["-C"])
        .arg(repository)
        .args(args)
        .env_clear()
        .env("PATH", "/usr/bin:/bin")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .stdin(Stdio::null())
        .stderr(Stdio::piped())
        .output()
        .map_err(|error| format!("git invocation failed: {error}"))?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        return Err(format!(
            "git {} failed: {}",
            args.join(" "),
            stderr.chars().take(512).collect::<String>()
        ));
    }
    Ok(output.stdout)
}

fn valid_commit_id(value: &str) -> bool {
    value.len() == 40 && value.bytes().all(|byte| byte.is_ascii_hexdigit())
}

fn parse_ls_tree_entry(raw: &[u8]) -> Option<(String, String, String, String)> {
    let tab = raw.iter().position(|byte| *byte == b'\t')?;
    let head = std::str::from_utf8(&raw[..tab]).ok()?;
    let path = std::str::from_utf8(&raw[tab + 1..]).ok()?;
    let mut parts = head.split_whitespace();
    let mode = parts.next()?.to_owned();
    let kind = parts.next()?.to_owned();
    let oid = parts.next()?.to_owned();
    Some((mode, kind, oid, path.to_owned()))
}

/// Scan the exact committed tree at `base_commit` from the Git object store.
pub fn scan_committed_tree(repository: &Path, base_commit: &str) -> Result<ScannedTree, String> {
    if !valid_commit_id(base_commit) {
        return Err("base commit must be an exact 40-character commit id".into());
    }
    let listing = run_git(
        repository,
        &["ls-tree", "-r", "-z", "--full-tree", base_commit],
    )?;
    let mut all_paths = Vec::new();
    let mut candidates = Vec::new();
    let mut truncated = false;
    let mut skipped_entries = 0usize;
    for raw in listing
        .split(|byte| *byte == 0)
        .filter(|entry| !entry.is_empty())
    {
        let Some((mode, kind, oid, path)) = parse_ls_tree_entry(raw) else {
            skipped_entries += 1;
            continue;
        };
        if all_paths.len() >= MAX_TREE_ENTRIES {
            truncated = true;
            skipped_entries += 1;
            continue;
        }
        all_paths.push(path.clone());
        // Symlinks and gitlinks are never followed or parsed.
        if kind != "blob" || mode == "120000" {
            continue;
        }
        if candidates.len() >= MAX_MANIFESTS {
            truncated = true;
            skipped_entries += 1;
            continue;
        }
        if is_manifest_path(&path) {
            candidates.push((oid, path));
        }
    }
    candidates.sort_by(|left, right| left.1.cmp(&right.1));
    let mut contents = BTreeMap::new();
    for (oid, path) in candidates {
        let bytes = match run_git(repository, &["cat-file", "blob", &oid]) {
            Ok(bytes) => bytes,
            Err(_) => {
                skipped_entries += 1;
                continue;
            }
        };
        if bytes.len() > MAX_MANIFEST_FILE_BYTES {
            truncated = true;
            skipped_entries += 1;
            continue;
        }
        match String::from_utf8(bytes) {
            Ok(text) => {
                contents.insert(path, text);
            }
            Err(_) => {
                skipped_entries += 1;
            }
        }
    }
    let mut inventory = scan_tree_contents(
        &contents,
        &all_paths,
        &format!("committed-tree:{base_commit}"),
    );
    inventory.truncated |= truncated;
    inventory.skipped_entries = inventory.skipped_entries.saturating_add(skipped_entries);
    Ok(ScannedTree {
        contents,
        inventory,
        all_paths,
        truncated,
        skipped_entries,
    })
}

fn should_skip_working_dir(name: &str) -> bool {
    matches!(
        name,
        ".git" | "node_modules" | "target" | ".venv" | "dist" | "build" | ".next" | "vendor"
    )
}

/// Bounded working-tree scan used only for stack detection; it never feeds
/// frozen dependency planning or knowledge evidence.
pub fn scan_working_tree(root: &Path) -> ScannedTree {
    let mut all_paths = Vec::new();
    let mut contents = BTreeMap::new();
    let mut truncated = false;
    let mut skipped_entries = 0usize;
    let mut stack = vec![(root.to_path_buf(), String::new())];
    while let Some((directory, prefix)) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&directory) else {
            skipped_entries += 1;
            continue;
        };
        let mut children = entries.flatten().collect::<Vec<_>>();
        children.sort_by_key(|entry| entry.file_name());
        for child in children {
            let Some(name) = child.file_name().to_str().map(str::to_owned) else {
                skipped_entries += 1;
                continue;
            };
            if should_skip_working_dir(&name) {
                continue;
            }
            let relative = if prefix.is_empty() {
                name.clone()
            } else {
                format!("{prefix}/{name}")
            };
            let Ok(metadata) = std::fs::symlink_metadata(child.path()) else {
                skipped_entries += 1;
                continue;
            };
            if metadata.file_type().is_symlink() {
                skipped_entries += 1;
                continue;
            }
            if metadata.is_dir() {
                if all_paths.len() >= MAX_TREE_ENTRIES {
                    truncated = true;
                    skipped_entries += 1;
                    continue;
                }
                stack.push((child.path(), relative));
                continue;
            }
            if !metadata.is_file() {
                continue;
            }
            if all_paths.len() >= MAX_TREE_ENTRIES {
                truncated = true;
                skipped_entries += 1;
                continue;
            }
            all_paths.push(relative.clone());
            if metadata.len() as usize > MAX_MANIFEST_FILE_BYTES {
                if is_manifest_path(&relative) {
                    truncated = true;
                    skipped_entries += 1;
                }
                continue;
            }
            if is_manifest_path(&relative) {
                if contents.len() >= MAX_SCANNED_MANIFESTS {
                    truncated = true;
                    skipped_entries += 1;
                    continue;
                }
                if let Ok(bytes) = std::fs::read(child.path())
                    && let Ok(text) = String::from_utf8(bytes)
                {
                    contents.insert(relative, text);
                } else {
                    skipped_entries += 1;
                }
            }
        }
    }
    let mut inventory = scan_tree_contents(&contents, &all_paths, "working-tree-stack-detection");
    inventory.truncated |= truncated;
    inventory.skipped_entries = inventory.skipped_entries.saturating_add(skipped_entries);
    ScannedTree {
        contents,
        inventory,
        all_paths,
        truncated,
        skipped_entries,
    }
}

/// Project/Profile dependency and knowledge policy. Defaults are Nix-first and
/// generic; adapters and registries are data and never restrict the model to a
/// closed language enum.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct DependencyPolicy {
    #[serde(default = "default_policy_mode")]
    pub mode: String,
    #[serde(default)]
    pub adapters: Vec<String>,
    #[serde(default)]
    pub excluded_adapters: Vec<String>,
    #[serde(default)]
    pub manifest_paths: Vec<String>,
    #[serde(default)]
    pub ignored_paths: Vec<String>,
    #[serde(default)]
    pub registries: Vec<String>,
    #[serde(default)]
    pub egress_hosts: Vec<String>,
}

fn default_policy_mode() -> String {
    "AUTO".into()
}

impl Default for DependencyPolicy {
    fn default() -> Self {
        Self {
            mode: default_policy_mode(),
            adapters: Vec::new(),
            excluded_adapters: Vec::new(),
            manifest_paths: Vec::new(),
            ignored_paths: Vec::new(),
            registries: Vec::new(),
            egress_hosts: Vec::new(),
        }
    }
}

impl DependencyPolicy {
    pub fn validate(&self) -> Result<(), String> {
        let mode = self.mode.trim().to_ascii_uppercase();
        if !matches!(
            mode.as_str(),
            "AUTO" | "NIX_PROVIDED" | "VENDOR_CACHE" | "BROKERED_FETCH"
        ) {
            return Err(
                "dependencies.mode must be AUTO, NIX_PROVIDED, VENDOR_CACHE or BROKERED_FETCH"
                    .into(),
            );
        }
        if self.adapters.len() > 64 || self.excluded_adapters.len() > 64 {
            return Err("dependencies adapter lists are bounded to 64".into());
        }
        for adapter in self.adapters.iter().chain(self.excluded_adapters.iter()) {
            let token = adapter.trim().to_ascii_lowercase();
            if token.is_empty() || token.len() > 64 || !is_known_adapter(&token) {
                return Err(format!("unknown dependency adapter `{adapter}`"));
            }
        }
        for label in [&self.manifest_paths, &self.ignored_paths] {
            if label.len() > 64 {
                return Err("dependencies path lists are bounded to 64".into());
            }
            for path in label {
                if !path_is_pattern(path) {
                    return Err(format!("unsafe dependency manifest path `{path}`"));
                }
            }
        }
        if self.registries.len() > 64 || self.egress_hosts.len() > 64 {
            return Err("dependencies registry/egress lists are bounded to 64".into());
        }
        for registry in &self.registries {
            validate_registry_value(registry)?;
        }
        for host in &self.egress_hosts {
            if host.is_empty()
                || host.len() > 255
                || host.chars().any(|c| c.is_whitespace() || c.is_control())
                || host.contains("://")
            {
                return Err(format!("invalid dependency egress host `{host}`"));
            }
        }
        Ok(())
    }

    pub fn normalized_mode(&self) -> String {
        self.mode.trim().to_ascii_uppercase()
    }

    pub fn path_selected(&self, path: &str) -> bool {
        if self
            .ignored_paths
            .iter()
            .any(|pattern| path_matches_pattern(path, pattern))
        {
            return false;
        }
        self.manifest_paths.is_empty()
            || self
                .manifest_paths
                .iter()
                .any(|pattern| path_matches_pattern(path, pattern))
    }

    pub fn adapter_selected(&self, adapter: &str) -> bool {
        !self
            .excluded_adapters
            .iter()
            .any(|excluded| excluded.eq_ignore_ascii_case(adapter))
            && (self.adapters.is_empty()
                || self
                    .adapters
                    .iter()
                    .any(|allowed| allowed.eq_ignore_ascii_case(adapter)))
    }
}

fn path_is_pattern(value: &str) -> bool {
    let trimmed = value.trim();
    if trimmed.is_empty()
        || trimmed.len() > 512
        || trimmed.starts_with('/')
        || trimmed.contains(':')
    {
        return false;
    }
    trimmed
        .split('/')
        .all(|part| !part.is_empty() && part != ".." && part != ".")
        && trimmed.chars().all(|character| !character.is_control())
}

fn path_matches_pattern(path: &str, pattern: &str) -> bool {
    let pattern = pattern.trim_end_matches('/');
    if path == pattern {
        return true;
    }
    if path.starts_with(&format!("{pattern}/")) {
        return true;
    }
    if pattern.contains('*') {
        return matches_pattern(path, pattern);
    }
    false
}

fn validate_registry_value(value: &str) -> Result<(), String> {
    let trimmed = value.trim();
    if trimmed.is_empty()
        || trimmed.len() > 512
        || trimmed
            .chars()
            .any(|character| character.is_whitespace() || character.is_control())
    {
        return Err(format!("invalid dependency registry `{value}`"));
    }
    let url = trimmed
        .strip_prefix("registry+")
        .or_else(|| trimmed.strip_prefix("sparse+"))
        .unwrap_or(trimmed);
    if trimmed.starts_with("registry+") || trimmed.starts_with("sparse+") || url.starts_with("http")
    {
        let parsed = reqwest::Url::parse(url)
            .map_err(|_| format!("invalid dependency registry URL `{value}`"))?;
        if !matches!(parsed.scheme(), "http" | "https")
            || parsed.host_str().is_none()
            || parsed.username() != ""
            || parsed.password().is_some()
            || parsed.query().is_some()
            || parsed.fragment().is_some()
        {
            return Err(format!(
                "dependency registry URL is not an allowed origin `{value}`"
            ));
        }
    }
    Ok(())
}

/// Build a generic planning dependency plan from a committed-tree inventory
/// and project policy. Nix/devenv conventions select NixProvided; vendor-cache
/// is selected only when committed cache evidence exists; brokered fetch uses
/// the selected adapter's trusted command templates and pinned lock/manifest
/// digest; unsupported manifests never collapse to NotRequired.
pub fn build_dependency_plan(
    inventory: &RepositoryInventory,
    policy: &DependencyPolicy,
) -> Result<crate::planning::DependencyPlan, String> {
    use crate::planning::{
        DependencyAdapterInput, DependencyItem, DependencyManifestRecord, DependencyPlan,
        DependencyStrategy,
    };

    policy.validate()?;
    let mode = policy.normalized_mode();
    let selected_records = inventory
        .manifest_records
        .iter()
        .filter(|record| policy.path_selected(&record.path))
        .filter(|record| {
            let kind = adapter(&record.adapter)
                .map(|adapter| adapter.kind.as_str())
                .unwrap_or("dependencies");
            kind != "discovery"
        })
        .filter(|record| {
            record.adapter == "nix"
                || record.adapter == "generic"
                || policy.adapter_selected(&record.adapter)
        })
        .collect::<Vec<_>>();
    let nix_records = selected_records
        .iter()
        .copied()
        .filter(|record| record.adapter == "nix")
        .collect::<Vec<_>>();
    let unsupported_records = selected_records
        .iter()
        .copied()
        .filter(|record| record.adapter == "generic" || record.kind == "unsupported")
        .collect::<Vec<_>>();
    let dependency_records = selected_records
        .iter()
        .copied()
        .filter(|record| {
            record.adapter != "nix" && record.adapter != "generic" && record.kind != "unsupported"
        })
        .collect::<Vec<_>>();
    let selected_unsupported_paths = inventory
        .unsupported_manifests
        .iter()
        .filter(|path| policy.path_selected(path))
        .cloned()
        .collect::<Vec<_>>();

    let map_manifest = |record: &&ManifestFile| DependencyManifestRecord {
        path: record.path.clone(),
        adapter: record.adapter.clone(),
        ecosystem: record.ecosystem.clone(),
        kind: record.kind.clone(),
        sha256: record.sha256.clone(),
    };
    let item_for = |library: &ManifestLibrary| DependencyItem {
        name: library.name.clone(),
        version: library.version_constraint.clone(),
        version_constraint: library.version_constraint.clone(),
        source: adapter(&library.adapter)
            .map(|adapter| {
                adapter
                    .registries
                    .first()
                    .cloned()
                    .unwrap_or_else(|| format!("manifest:{}", library.manifest))
            })
            .unwrap_or_else(|| format!("manifest:{}", library.manifest)),
        license: "UNKNOWN".into(),
        checksum: String::new(),
        advisory_status: "NOT_CHECKED".into(),
        sbom_ref: String::new(),
        adapter: library.adapter.clone(),
        manifest: library.manifest.clone(),
        section: library.section.clone(),
        pinned: library.pinned,
    };

    if dependency_records.is_empty()
        && unsupported_records.is_empty()
        && selected_unsupported_paths.is_empty()
    {
        if !nix_records.is_empty() {
            if mode == "VENDOR_CACHE" || mode == "BROKERED_FETCH" {
                return Err(format!(
                    "dependencies.mode {mode} requires dependency manifests, but only Nix/devenv conventions were found"
                ));
            }
            let mut manifest_records = nix_records.iter().map(&map_manifest).collect::<Vec<_>>();
            manifest_records.sort_by(|left, right| left.path.cmp(&right.path));
            let lockfile = nix_records.iter().find(|record| {
                record.kind == "lockfile"
                    && basename(&record.path).eq_ignore_ascii_case("flake.lock")
            });
            let evidence_refs = manifest_records
                .iter()
                .map(|record| record.path.clone())
                .collect::<Vec<_>>();
            let items = inventory
                .libraries
                .iter()
                .filter(|library| library.adapter == "nix")
                .filter(|library| policy.path_selected(&library.manifest))
                .take(MAX_INVENTORY_LIBRARIES)
                .map(&item_for)
                .collect();
            return Ok(DependencyPlan {
                strategy: DependencyStrategy::NixProvided,
                adapter: "nix".into(),
                adapters: vec!["nix".into()],
                adapter_inputs: vec![DependencyAdapterInput {
                    adapter: "nix".into(),
                    manifests: evidence_refs.clone(),
                    lockfile_path: lockfile
                        .map(|record| record.path.clone())
                        .unwrap_or_default(),
                    lockfile_sha256: lockfile
                        .map(|record| record.sha256.clone())
                        .unwrap_or_default(),
                    vendor_path: String::new(),
                    registry: String::new(),
                    allowed_registries: Vec::new(),
                }],
                manifests: manifest_records,
                items,
                cache_ref: String::new(),
                lockfile_path: lockfile
                    .map(|record| record.path.clone())
                    .unwrap_or_default(),
                lockfile_sha256: lockfile
                    .map(|record| record.sha256.clone())
                    .unwrap_or_default(),
                vendor_path: String::new(),
                registry: String::new(),
                allowed_registries: Vec::new(),
                sbom_ref: "artifacts/sbom.json".into(),
                evidence_refs,
                owner_approval: None,
                truncated: inventory.truncated,
                skipped_entries: inventory.skipped_entries,
            });
        }
        if mode == "NIX_PROVIDED" {
            return Err(
                "dependencies.mode NIX_PROVIDED requires committed Nix/devenv conventions".into(),
            );
        }
        if mode == "VENDOR_CACHE" || mode == "BROKERED_FETCH" {
            return Err(format!(
                "dependencies.mode {mode} requires at least one dependency manifest"
            ));
        }
        return Ok(DependencyPlan::default());
    }

    if mode == "NIX_PROVIDED" {
        if nix_records.is_empty() {
            return Err(
                "dependencies.mode NIX_PROVIDED requires committed Nix/devenv conventions".into(),
            );
        }
        let adapter = &nix_records[0].adapter;
        let manifests = nix_records.iter().map(map_manifest).collect::<Vec<_>>();
        let evidence_refs = manifests
            .iter()
            .map(|record| record.path.clone())
            .collect::<Vec<_>>();
        return Ok(DependencyPlan {
            strategy: DependencyStrategy::NixProvided,
            adapter: adapter.clone(),
            adapters: vec![adapter.clone()],
            adapter_inputs: vec![DependencyAdapterInput {
                adapter: adapter.clone(),
                manifests: evidence_refs.clone(),
                lockfile_path: String::new(),
                lockfile_sha256: String::new(),
                vendor_path: String::new(),
                registry: String::new(),
                allowed_registries: Vec::new(),
            }],
            manifests,
            items: Vec::new(),
            cache_ref: String::new(),
            lockfile_path: String::new(),
            lockfile_sha256: String::new(),
            vendor_path: String::new(),
            registry: String::new(),
            allowed_registries: Vec::new(),
            sbom_ref: "artifacts/sbom.json".into(),
            evidence_refs,
            owner_approval: None,
            truncated: inventory.truncated,
            skipped_entries: inventory.skipped_entries,
        });
    }

    if !unsupported_records.is_empty() || !selected_unsupported_paths.is_empty() {
        let mut manifests = unsupported_records
            .iter()
            .map(&map_manifest)
            .collect::<Vec<_>>();
        for path in &selected_unsupported_paths {
            if !manifests.iter().any(|record| record.path == *path) {
                let sha256 = inventory
                    .manifest_records
                    .iter()
                    .find(|record| record.path == *path)
                    .map(|record| record.sha256.clone())
                    .unwrap_or_default();
                manifests.push(DependencyManifestRecord {
                    path: path.clone(),
                    adapter: "generic".into(),
                    ecosystem: "unknown".into(),
                    kind: "unsupported".into(),
                    sha256,
                });
            }
        }
        manifests.sort_by(|left, right| left.path.cmp(&right.path));
        let evidence_refs = manifests
            .iter()
            .map(|record| record.path.clone())
            .collect::<Vec<_>>();
        return Ok(DependencyPlan {
            strategy: DependencyStrategy::Unsupported,
            adapter: "generic".into(),
            adapters: vec!["generic".into()],
            adapter_inputs: Vec::new(),
            manifests,
            items: Vec::new(),
            cache_ref: String::new(),
            lockfile_path: String::new(),
            lockfile_sha256: String::new(),
            vendor_path: String::new(),
            registry: String::new(),
            allowed_registries: Vec::new(),
            sbom_ref: "artifacts/sbom.json".into(),
            evidence_refs,
            owner_approval: None,
            truncated: inventory.truncated,
            skipped_entries: inventory.skipped_entries,
        });
    }

    // Supported dependency adapters; deterministic registry order with policy
    // preference when configured.
    let mut adapter_ids = dependency_records
        .iter()
        .map(|record| record.adapter.clone())
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect::<Vec<_>>();
    let registry_order = adapter_registry()
        .iter()
        .enumerate()
        .map(|(index, adapter)| (adapter.id.as_str(), index))
        .collect::<BTreeMap<_, _>>();
    adapter_ids.sort_by_key(|id| {
        let preference = policy
            .adapters
            .iter()
            .position(|allowed| allowed.eq_ignore_ascii_case(id))
            .unwrap_or(usize::MAX);
        (
            preference,
            *registry_order.get(id.as_str()).unwrap_or(&usize::MAX),
            id.clone(),
        )
    });
    let primary_adapter = adapter_ids
        .first()
        .cloned()
        .ok_or_else(|| "no supported dependency adapter selected".to_string())?;
    let primary_adapter_def = adapter(&primary_adapter)
        .ok_or_else(|| format!("unknown dependency adapter `{primary_adapter}`"))?;
    if primary_adapter_def.kind != "dependencies" {
        return Err("selected dependency adapter has no acquisition commands".into());
    }

    let mut manifests = dependency_records
        .iter()
        .map(map_manifest)
        .collect::<Vec<_>>();
    manifests.sort_by(|left, right| left.path.cmp(&right.path));
    manifests.dedup_by(|left, right| left.path == right.path);

    let mut adapter_inputs = Vec::new();
    for adapter_id in &adapter_ids {
        let adapter_def = adapter(adapter_id)
            .ok_or_else(|| format!("unknown dependency adapter `{adapter_id}`"))?;
        let manifest_paths = manifests
            .iter()
            .filter(|record| record.adapter == *adapter_id && !record.path.ends_with(".lock"))
            .map(|record| record.path.clone())
            .collect::<Vec<_>>();
        let manifests_for_adapter = if manifest_paths.is_empty() {
            manifests
                .iter()
                .filter(|record| record.adapter == *adapter_id)
                .map(|record| record.path.clone())
                .collect::<Vec<_>>()
        } else {
            manifest_paths
        };
        let lockfile_record = dependency_records
            .iter()
            .filter(|record| record.adapter == *adapter_id && record.kind == "lockfile")
            .min_by_key(|record| record.path.clone());
        let pinned_record = lockfile_record.or_else(|| {
            dependency_records
                .iter()
                .find(|record| record.adapter == *adapter_id && record.kind == "manifest")
        });
        let pinned_record = pinned_record.ok_or_else(|| {
            format!("adapter `{adapter_id}` has no committed pinned manifest or lockfile")
        })?;
        let vendor_evidence = inventory
            .vendor_cache
            .iter()
            .find(|evidence| evidence.adapter == *adapter_id && evidence.committed);
        let vendor_path = vendor_evidence
            .map(|evidence| evidence.path.clone())
            .or_else(|| adapter_def.vendor_paths.first().cloned())
            .unwrap_or_else(|| "vendor".into());
        let mut allowed_registries = adapter_def.registries.clone();
        if !policy.registries.is_empty() {
            let mut configured = policy.registries.clone();
            configured.sort();
            configured.dedup();
            if configured.iter().any(|registry| {
                adapter_def
                    .registries
                    .iter()
                    .any(|default| normalize_registry(default) == normalize_registry(registry))
                    || policy
                        .adapters
                        .iter()
                        .any(|a| a.eq_ignore_ascii_case(adapter_id))
            }) {
                allowed_registries = configured;
            } else {
                return Err(format!(
                    "dependencies.registries contains a registry not permitted for adapter `{adapter_id}`"
                ));
            }
        }
        let registry = allowed_registries
            .first()
            .cloned()
            .ok_or_else(|| format!("adapter `{adapter_id}` has no configured registry"))?;
        adapter_inputs.push(DependencyAdapterInput {
            adapter: adapter_id.clone(),
            manifests: manifests_for_adapter,
            lockfile_path: pinned_record.path.clone(),
            lockfile_sha256: pinned_record.sha256.clone(),
            vendor_path,
            registry,
            allowed_registries,
        });
    }
    let primary_input = adapter_inputs
        .iter()
        .find(|input| input.adapter == primary_adapter)
        .cloned()
        .ok_or_else(|| "primary adapter input missing".to_string())?;
    let all_have_vendor = adapter_inputs.iter().all(|input| {
        inventory
            .vendor_cache
            .iter()
            .any(|evidence| evidence.adapter == input.adapter && evidence.committed)
    });
    let any_have_vendor = adapter_inputs.iter().any(|input| {
        inventory
            .vendor_cache
            .iter()
            .any(|evidence| evidence.adapter == input.adapter && evidence.committed)
    });
    let strategy = if mode == "VENDOR_CACHE" {
        if !all_have_vendor {
            return Err(
                "dependencies.mode VENDOR_CACHE requires committed vendor/cache evidence for every selected adapter".into(),
            );
        }
        DependencyStrategy::VendorCache
    } else if mode == "BROKERED_FETCH" {
        DependencyStrategy::BrokeredFetch
    } else if all_have_vendor {
        DependencyStrategy::VendorCache
    } else if any_have_vendor {
        DependencyStrategy::Both
    } else {
        DependencyStrategy::BrokeredFetch
    };
    let items = inventory
        .libraries
        .iter()
        .filter(|library| adapter_ids.iter().any(|id| id == &library.adapter))
        .filter(|library| policy.path_selected(&library.manifest))
        .take(MAX_INVENTORY_LIBRARIES)
        .map(&item_for)
        .collect::<Vec<_>>();
    let evidence_refs = manifests
        .iter()
        .map(|record| record.path.clone())
        .collect::<Vec<_>>();
    Ok(DependencyPlan {
        strategy,
        adapter: primary_adapter.clone(),
        adapters: adapter_ids.clone(),
        adapter_inputs,
        manifests,
        items,
        cache_ref: if strategy.uses_vendor() {
            primary_input.vendor_path.clone()
        } else {
            String::new()
        },
        lockfile_path: primary_input.lockfile_path.clone(),
        lockfile_sha256: primary_input.lockfile_sha256.clone(),
        vendor_path: primary_input.vendor_path.clone(),
        registry: primary_input.registry.clone(),
        allowed_registries: primary_input.allowed_registries.clone(),
        sbom_ref: "artifacts/sbom.json".into(),
        evidence_refs,
        owner_approval: None,
        truncated: inventory.truncated,
        skipped_entries: inventory.skipped_entries,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tree(entries: &[(&str, &str)]) -> BTreeMap<String, String> {
        entries
            .iter()
            .map(|(path, content)| ((*path).to_owned(), (*content).to_owned()))
            .collect()
    }

    #[test]
    fn registry_is_data_driven_and_multi_ecosystem() {
        assert!(is_known_adapter("cargo"));
        assert!(is_known_adapter("pnpm"));
        assert!(is_known_adapter("python-uv"));
        assert!(is_known_adapter("go"));
        assert!(is_known_adapter("nix"));
        assert!(is_known_adapter("generic"));
        assert!(
            default_allowed_registries()
                .iter()
                .any(|registry| registry.contains("npmjs"))
        );
        assert!(
            default_allowed_registries()
                .iter()
                .any(|registry| registry.contains("pypi"))
        );
        assert!(
            default_allowed_registries()
                .iter()
                .any(|registry| registry.contains("golang"))
        );
    }

    #[test]
    fn monorepo_inventory_handles_nested_workspaces_and_pinned_semantics() {
        let contents = tree(&[
            (
                "Cargo.toml",
                "[workspace]\nmembers=[\"crates/app\"]\n[workspace.dependencies]\nserde = \"1.0.210\"\n",
            ),
            (
                "crates/app/Cargo.toml",
                "[package]\nname=\"app\"\nversion=\"0.1.0\"\n[dependencies]\nserde = { version = \"1.0.210\" }\ntokio = \"1\"\n[dev-dependencies]\ninsta = \"*\"\n",
            ),
            (
                "web/package.json",
                r#"{"dependencies":{"react":"18.3.1","vite":"^5.4.0"},"devDependencies":{"vitest":"1.0.0"}}"#,
            ),
            ("web/pnpm-lock.yaml", "lockfileVersion: '9.0'\n"),
            (
                "service/pyproject.toml",
                "[project]\nname='svc'\ndependencies = [\"requests==2.32.3\", \"fastapi>=0.115\"]\n[tool.poetry.group.dev.dependencies]\npytest = \"^8.0\"\n",
            ),
            (
                "service/uv.lock",
                "[[package]]\nname = \"requests\"\nversion = \"2.32.3\"\n",
            ),
            (
                "go/go.mod",
                "module example.com/x\n\ngo 1.22\n\nrequire (\n\tgithub.com/gin-gonic/gin v1.10.0\n\tgolang.org/x/text v0.17.0 // indirect\n)\n",
            ),
            (
                "flake.nix",
                "{ inputs.nixpkgs.url = \"github:NixOS/nixpkgs\"; }\n",
            ),
            (
                "flake.lock",
                r#"{"nodes":{"root":{"inputs":{"nixpkgs":"nixpkgs"}},"nixpkgs":{"locked":{"owner":"NixOS","repo":"nixpkgs","rev":"ac62194c3917d5f474c1a844b6fd6da2db95077d"}}}}"#,
            ),
            ("devenv.nix", "{ pkgs, ... }: { }\n"),
        ]);
        let inventory = scan_contents(&contents);
        let names = inventory
            .libraries
            .iter()
            .map(|library| {
                (
                    library.name.as_str(),
                    library.adapter.as_str(),
                    library.pinned,
                )
            })
            .collect::<Vec<_>>();
        assert!(names.contains(&("serde", "cargo", true)));
        assert!(names.contains(&("tokio", "cargo", false)));
        assert!(names.contains(&("insta", "cargo", false)));
        assert!(names.contains(&("react", "pnpm", true)));
        assert!(names.contains(&("vite", "pnpm", false)));
        assert!(names.contains(&("requests", "python-uv", true)));
        assert!(names.contains(&("fastapi", "python-uv", false)));
        assert!(names.contains(&("pytest", "python-uv", false)));
        assert!(names.contains(&("github.com/gin-gonic/gin", "go", true)));
        assert!(inventory.adapters.contains(&"cargo".into()));
        assert!(inventory.adapters.contains(&"pnpm".into()));
        assert!(inventory.adapters.contains(&"python-uv".into()));
        assert!(inventory.adapters.contains(&"go".into()));
        assert!(inventory.adapters.contains(&"nix".into()));
        let repeated = scan_contents(&contents);
        assert_eq!(inventory, repeated);
    }

    #[test]
    fn nix_conventions_select_nix_provided_and_never_cargo() {
        let contents = tree(&[
            ("flake.nix", "{ }\n"),
            ("flake.lock", "{\"nodes\":{\"root\":{\"inputs\":{}}}}\n"),
            ("devenv.nix", "{ }\n"),
        ]);
        let inventory = scan_contents(&contents);
        let plan = build_dependency_plan(&inventory, &DependencyPolicy::default()).unwrap();
        assert_eq!(
            plan.strategy,
            crate::planning::DependencyStrategy::NixProvided
        );
        assert_eq!(plan.adapter, "nix");
        assert!(
            plan.adapter_inputs
                .iter()
                .all(|input| input.adapter == "nix")
        );
        assert!(!plan.strategy.requires_acquisition());
    }

    #[test]
    fn unsupported_manifest_produces_generic_evidence_not_not_required() {
        let contents = tree(&[("pom.xml", "<project/>\n")]);
        let inventory = scan_contents(&contents);
        assert_eq!(inventory.unsupported_manifests, vec!["pom.xml"]);
        let plan = build_dependency_plan(&inventory, &DependencyPolicy::default()).unwrap();
        assert_eq!(
            plan.strategy,
            crate::planning::DependencyStrategy::Unsupported
        );
        assert_eq!(plan.adapter, "generic");
        assert!(!plan.manifests.is_empty());
    }

    #[test]
    fn vendor_cache_requires_committed_vendor_evidence() {
        let contents = tree(&[
            ("Cargo.toml", "[dependencies]\nserde = \"1.0.210\"\n"),
            (
                "Cargo.lock",
                "version = 4\n[[package]]\nname=\"serde\"\nversion=\"1.0.210\"\n",
            ),
        ]);
        let inventory = scan_contents(&contents);
        let plan = build_dependency_plan(&inventory, &DependencyPolicy::default()).unwrap();
        assert_eq!(
            plan.strategy,
            crate::planning::DependencyStrategy::BrokeredFetch
        );
        let mut policy = DependencyPolicy {
            mode: "VENDOR_CACHE".into(),
            ..DependencyPolicy::default()
        };
        let error = build_dependency_plan(&inventory, &policy).unwrap_err();
        assert!(error.contains("committed vendor/cache"), "{error}");
        policy.mode = "AUTO".into();
        let committed = tree(&[
            ("Cargo.toml", "[dependencies]\nserde = \"1.0.210\"\n"),
            (
                "Cargo.lock",
                "version = 4\n[[package]]\nname=\"serde\"\nversion=\"1.0.210\"\n",
            ),
            ("vendor/serde/Cargo.toml", "[package]\nname=\"serde\"\n"),
        ]);
        let inventory = scan_tree_contents(
            &committed,
            &committed.keys().cloned().collect::<Vec<_>>(),
            "test",
        );
        let plan = build_dependency_plan(&inventory, &policy).unwrap();
        assert_eq!(
            plan.strategy,
            crate::planning::DependencyStrategy::VendorCache
        );
        assert_eq!(plan.cache_ref, "vendor");
    }

    #[test]
    fn python_requirements_and_pipfile_use_their_adapter_parsers() {
        let contents = tree(&[
            (
                "requirements.txt",
                "# deps\nrequests==2.32.3\nfastapi>=0.115\n-r other.txt\n",
            ),
            (
                "Pipfile",
                "[packages]\nflask = \"==3.0.3\"\nclick = \">=8\"\n[dev-packages]\npytest = \"==8.3.2\"\n",
            ),
        ]);
        let inventory = scan_contents(&contents);
        assert!(inventory.libraries.iter().any(|library| {
            library.name == "requests"
                && library.adapter == "python-pip"
                && library.section == "requirements"
                && library.pinned
        }));
        assert!(inventory.libraries.iter().any(|library| {
            library.name == "fastapi" && library.adapter == "python-pip" && !library.pinned
        }));
        assert!(inventory.libraries.iter().any(|library| {
            library.name == "flask"
                && library.adapter == "python-pipenv"
                && library.section == "packages"
                && library.pinned
        }));
        assert!(inventory.libraries.iter().any(|library| {
            library.name == "click" && library.adapter == "python-pipenv" && !library.pinned
        }));
    }

    #[test]
    fn unsafe_policy_values_are_rejected() {
        let policy = DependencyPolicy {
            manifest_paths: vec!["../escape".into()],
            ..DependencyPolicy::default()
        };
        assert!(policy.validate().is_err());
        let policy = DependencyPolicy {
            registries: vec!["https://user:pass@example.invalid".into()],
            ..DependencyPolicy::default()
        };
        assert!(policy.validate().is_err());
        let policy = DependencyPolicy {
            adapters: vec!["unknown-adapter".into()],
            ..DependencyPolicy::default()
        };
        assert!(policy.validate().is_err());
    }
}
