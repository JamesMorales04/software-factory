//! Deterministic CycloneDX 1.5 SBOM and licence evidence.
//!
//! Behavior-preserving port of
//! `deploy/environment-builder/environment_builder/sbom.py`. Only plan-selected
//! packages participate in the licence gate; transitive closure entries are
//! recorded for provenance and marked `NOASSERTION`. The deterministic
//! serializer is retained because it is the frozen contract shape; a generic
//! CycloneDX crate is evaluated in the action record but not allowed to change
//! that shape.

use regex::Regex;
use serde_json::{Value, json};

use crate::planning::environment::{ClosureLicense, EnvironmentBlockerCode, EnvironmentError};
use uuid::Uuid;

use super::nix::ClosureEntry;
use super::util::{
    BUILDER_POLICY_REVISION, LICENSE_POLICY_REVISION, SCHEMA_VERSION, builder_error,
    canonical_json, pretty_json, sha256_bytes, sha256_text,
};

const SUBSTRATE: &[(&str, &str, &str, &str, &str)] = &[
    (
        "nix",
        "pinned by builder receipt",
        "LGPL-2.1-only",
        "https://github.com/NixOS/nix/blob/master/COPYING",
        "Nix is invoked as a separate LGPL-2.1 tool; Factory does not link Nix libraries. Preserve the license, notices and source/relink offer when distributing a modified Nix binary.",
    ),
    (
        "nixpkgs",
        "pinned by the environment plan",
        "MIT",
        "https://github.com/NixOS/nixpkgs/blob/master/COPYING",
        "Copyright 2003-2026 Eelco Dolstra and the Nixpkgs/NixOS contributors. Preserve the MIT copyright and permission notice. Each selected package retains its own license.",
    ),
    (
        "devenv",
        "pinned by builder receipt",
        "Apache-2.0",
        "https://github.com/cachix/devenv/blob/main/LICENSE",
        "Apache License 2.0. Retain notices and any NOTICE text, mark modified files and comply with the patent-termination terms. The repository LICENSE and Cargo.toml are authoritative.",
    ),
];

fn store_name() -> &'static Regex {
    static NAME: std::sync::OnceLock<Regex> = std::sync::OnceLock::new();
    NAME.get_or_init(|| Regex::new(r"^[a-z0-9]{32}-(.+)$").expect("static store name pattern"))
}

fn version_pattern() -> &'static Regex {
    static VERSION: std::sync::OnceLock<Regex> = std::sync::OnceLock::new();
    VERSION.get_or_init(|| {
        Regex::new(r"^(?P<name>.+?)-(?P<version>[0-9][A-Za-z0-9._+-]*)$")
            .expect("static store version pattern")
    })
}

pub fn split_store_path(path: &str) -> (String, String) {
    let base = path.rsplit('/').next().unwrap_or(path);
    let Some(captures) = store_name().captures(base) else {
        return (base.to_owned(), "unknown".to_owned());
    };
    let name = captures.get(1).map(|m| m.as_str()).unwrap_or_default();
    if let Some(captures) = version_pattern().captures(name) {
        return (
            captures
                .name("name")
                .map(|m| m.as_str())
                .unwrap_or_default()
                .to_owned(),
            captures
                .name("version")
                .map(|m| m.as_str())
                .unwrap_or_default()
                .to_owned(),
        );
    }
    (name.to_owned(), "unknown".to_owned())
}

// The CycloneDX component fields are positional contract fields; grouping them
// would only move the same eight values into a temporary struct.
#[allow(clippy::too_many_arguments)]
fn component(
    name: &str,
    version: &str,
    license_value: &str,
    scope: &str,
    source: &str,
    sha256: &str,
    attribution: &str,
    version_constraint: &str,
) -> Value {
    let mut properties = vec![
        json!({"name": "factory:license-attribution", "value": truncate_chars(attribution, 2_000)}),
        json!({"name": "factory:source", "value": truncate_chars(source, 2_000)}),
    ];
    if !version_constraint.is_empty() {
        properties.push(json!({
            "name": "factory:version-constraint",
            "value": truncate_chars(version_constraint, 64),
        }));
    }
    let licenses = if license_value == "NOASSERTION" {
        properties.push(json!({"name": "factory:license-status", "value": "NOASSERTION"}));
        Vec::new()
    } else {
        vec![json!({"license": {"id": license_value}})]
    };
    let mut component = json!({
        "type": "library",
        "bom-ref": format!("pkg:{name}@{version}"),
        "name": name,
        "version": version,
        "scope": scope,
        "licenses": licenses,
        "properties": properties,
    });
    if !sha256.is_empty() {
        component["hashes"] = json!([{"alg": "SHA-256", "content": sha256}]);
    }
    component
}

fn truncate_chars(value: &str, limit: usize) -> String {
    value.chars().take(limit).collect()
}

fn as_str(value: Option<&Value>) -> String {
    value.and_then(Value::as_str).unwrap_or_default().to_owned()
}

fn uuid5_url(name: &str) -> String {
    // Python uuid.NAMESPACE_URL is 6ba7b811-9dad-11d1-80b4-00c04fd430c8.
    const NAMESPACE_URL: [u8; 16] = [
        0x6b, 0xa7, 0xb8, 0x11, 0x9d, 0xad, 0x11, 0xd1, 0x80, 0xb4, 0x00, 0xc0, 0x4f, 0xd4, 0x30,
        0xc8,
    ];
    let mut data = Vec::with_capacity(16 + name.len());
    data.extend_from_slice(&NAMESPACE_URL);
    data.extend_from_slice(name.as_bytes());
    let digest = ring::digest::digest(&ring::digest::SHA1_FOR_LEGACY_USE_ONLY, &data);
    let mut bytes = [0u8; 16];
    bytes.copy_from_slice(&digest.as_ref()[..16]);
    bytes[6] = (bytes[6] & 0x0f) | 0x50;
    bytes[8] = (bytes[8] & 0x3f) | 0x80;
    Uuid::from_bytes(bytes).to_string()
}

pub fn build_sbom(
    spec: &Value,
    plan: &Value,
    manifest: &[ClosureEntry],
    closure_licenses: &[ClosureLicense],
    packages: &[Value],
    nix_version: &str,
    devenv_version: &str,
) -> Result<Value, EnvironmentError> {
    let mut components = Vec::new();
    for (name, version, license, source, attribution) in SUBSTRATE {
        components.push(component(
            name,
            version,
            license,
            "required",
            source,
            "",
            attribution,
            "",
        ));
    }
    let mut plan_entries: std::collections::BTreeMap<String, Value> =
        std::collections::BTreeMap::new();
    if let Some(entries) = plan
        .get("licenseInventory")
        .and_then(|inventory| inventory.get("entries"))
        .and_then(Value::as_array)
    {
        for entry in entries.iter().filter(|entry| entry.is_object()) {
            plan_entries.insert(as_str(entry.get("name")).to_lowercase(), entry.clone());
        }
    }
    let mut observed_packages: std::collections::BTreeMap<(String, String), Value> =
        std::collections::BTreeMap::new();
    for entry in packages.iter().filter(|entry| entry.is_object()) {
        observed_packages.insert(
            (
                as_str(entry.get("name")).to_lowercase(),
                as_str(entry.get("attr")),
            ),
            entry.clone(),
        );
    }
    if let Some(plan_packages) = plan.get("packages").and_then(Value::as_array) {
        for package in plan_packages.iter().filter(|package| package.is_object()) {
            let name = as_str(package.get("name"));
            let constraint = as_str(package.get("version"));
            let attr_value = as_str(package.get("attr"));
            let attr = if attr_value.trim().is_empty() {
                name.clone()
            } else {
                attr_value
            };
            let observed = observed_packages
                .get(&(name.to_lowercase(), attr))
                .cloned()
                .unwrap_or(Value::Null);
            let observed_version = as_str(observed.get("version"));
            let version = if observed_version.trim().is_empty() {
                constraint.clone()
            } else {
                observed_version
            };
            let selected = plan_entries.get(&name.to_lowercase());
            components.push(component(
                &name,
                &version,
                &as_str(Some(package.get("license").unwrap_or(&Value::Null))),
                "required",
                &as_str(package.get("source")),
                &as_str(package.get("sha256")),
                &as_str(package.get("attribution")),
                &constraint,
            ));
            if let Some(selected) = selected
                && selected.get("license") != package.get("license")
            {
                return Err(builder_error(
                    EnvironmentBlockerCode::EnvironmentLicenseUnknown,
                    "contradictory selected-package license",
                ));
            }
        }
    }
    if let Some(browsers) = plan.get("browsers").and_then(Value::as_array) {
        for browser in browsers.iter().filter(|browser| browser.is_object()) {
            let name = as_str(browser.get("name"));
            let version = as_str(browser.get("version"));
            let selected = plan_entries.get(&name.to_lowercase());
            let (license, attribution) = selected
                .map(|entry| {
                    (
                        as_str(entry.get("license")),
                        as_str(entry.get("attribution")),
                    )
                })
                .unwrap_or_else(|| ("NOASSERTION".to_owned(), String::new()));
            components.push(component(
                &name,
                &version,
                &license,
                "required",
                &as_str(browser.get("source")),
                "",
                &attribution,
                "",
            ));
        }
    }
    let closure_by_path: std::collections::BTreeMap<String, &ClosureLicense> = closure_licenses
        .iter()
        .map(|entry| (entry.path.clone(), entry))
        .collect();
    for entry in manifest {
        let (mut name, mut version) = split_store_path(&entry.path);
        if name.is_empty() {
            continue;
        }
        let observed = closure_by_path.get(&entry.path);
        let observed_name = observed.map(|entry| entry.name.trim()).unwrap_or_default();
        let observed_version = observed
            .map(|entry| entry.version.trim())
            .unwrap_or_default();
        let observed_license = observed
            .map(|entry| entry.license.trim())
            .unwrap_or_default();
        if !observed_name.is_empty() {
            name = observed_name.to_owned();
        }
        if !observed_version.is_empty() {
            version = observed_version.to_owned();
        }
        components.push(component(
            &name,
            &version,
            if observed_license.is_empty() {
                "NOASSERTION"
            } else {
                observed_license
            },
            "excluded",
            "",
            "",
            if observed_license.is_empty() {
                "Transitive Nix closure entry recorded for SBOM provenance; not a License Gate approval."
            } else {
                "Transitive Nix closure entry with builder-observed package metadata; not a License Gate approval."
            },
            "",
        ));
    }
    components.sort_by(|left, right| {
        let left_key = (
            as_str(left.get("name")),
            as_str(left.get("version")),
            as_str(left.get("bom-ref")),
        );
        let right_key = (
            as_str(right.get("name")),
            as_str(right.get("version")),
            as_str(right.get("bom-ref")),
        );
        left_key.cmp(&right_key)
    });
    let spec_sha = as_str(spec.get("specSha256"));
    let serial = uuid5_url(&format!("software-factory:environment:{spec_sha}"));
    let metadata = json!({
        "timestamp": spec.get("frozenAt").and_then(Value::as_str).unwrap_or("1970-01-01T00:00:00Z"),
        "tools": {
            "components": [{
                "type": "application",
                "name": "factory-environment-builder",
                "version": BUILDER_POLICY_REVISION,
            }],
        },
        "component": {
            "type": "application",
            "bom-ref": format!("spec:{spec_sha}"),
            "name": "factory-environment",
            "version": spec_sha.chars().take(12).collect::<String>(),
            "properties": [
                {"name": "factory:spec-sha256", "value": spec_sha},
                {"name": "factory:plan-sha256", "value": as_str(plan.get("planSha256"))},
                {"name": "factory:nix-version", "value": nix_version},
                {"name": "factory:devenv-version", "value": devenv_version},
                {"name": "factory:platform", "value": as_str(spec.get("platform"))},
                {"name": "factory:license-policy-revision", "value": LICENSE_POLICY_REVISION},
            ],
        },
    });
    Ok(json!({
        "bomFormat": "CycloneDX",
        "specVersion": "1.5",
        "serialNumber": format!("urn:uuid:{serial}"),
        "version": 1,
        "metadata": metadata,
        "components": components,
    }))
}

/// Report duplicated `bom-ref` values without changing the frozen output.
///
/// The inherited Python SBOM can emit one `pkg:<name>@<version>` for a selected
/// package and again for the same transitive closure path with `scope=excluded`.
/// CycloneDX 1.5 requires unique `bom-ref`; this helper is diagnostic evidence for
/// a reviewed contract change, not an enforcement mechanism.
pub fn duplicate_bom_refs(sbom: &Value) -> Vec<String> {
    let mut counts: std::collections::BTreeMap<String, usize> = std::collections::BTreeMap::new();
    if let Some(components) = sbom.get("components").and_then(Value::as_array) {
        for component in components {
            if let Some(bom_ref) = component.get("bom-ref").and_then(Value::as_str) {
                *counts.entry(bom_ref.to_owned()).or_default() += 1;
            }
        }
    }
    counts
        .into_iter()
        .filter(|(_, count)| *count > 1)
        .map(|(bom_ref, _)| bom_ref)
        .collect()
}

pub fn sbom_text(sbom: &Value) -> Result<String, EnvironmentError> {
    pretty_json(sbom).map_err(|error| {
        builder_error(
            EnvironmentBlockerCode::EnvironmentBuildFailed,
            format!("cannot serialize the SBOM: {error}"),
        )
    })
}

pub fn sbom_sha256(sbom: &Value) -> Result<String, EnvironmentError> {
    Ok(sha256_bytes(sbom_text(sbom)?.as_bytes()))
}

pub fn license_inventory_copy(plan: &Value) -> Result<Value, EnvironmentError> {
    let inventory = plan
        .get("licenseInventory")
        .filter(|value| value.is_object())
        .ok_or_else(|| {
            builder_error(
                EnvironmentBlockerCode::EnvironmentLicenseUnknown,
                "the plan has no license inventory",
            )
        })?;
    let catalog_sha = inventory
        .get("catalogSha256")
        .and_then(Value::as_str)
        .filter(|value| !value.is_empty())
        .ok_or_else(|| {
            builder_error(
                EnvironmentBlockerCode::EnvironmentLicenseUnknown,
                "the plan license inventory has no catalogue hash",
            )
        })?;
    let profile_sha = inventory
        .get("profileSha256")
        .and_then(Value::as_str)
        .filter(|value| !value.is_empty())
        .ok_or_else(|| {
            builder_error(
                EnvironmentBlockerCode::EnvironmentLicenseUnknown,
                "the plan license inventory has no profile hash",
            )
        })?;
    Ok(json!({
        "schemaVersion": inventory.get("schemaVersion").and_then(Value::as_u64).unwrap_or(u64::from(SCHEMA_VERSION)),
        "policyRevision": inventory.get("policyRevision").and_then(Value::as_str).unwrap_or(LICENSE_POLICY_REVISION),
        "catalogSha256": catalog_sha,
        "profileSha256": profile_sha,
        "allowUnfree": false,
        "entries": inventory.get("entries").cloned().unwrap_or_else(|| Value::Array(Vec::new())),
        "overrides": inventory.get("overrides").cloned().unwrap_or_else(|| Value::Array(Vec::new())),
        "blockers": inventory.get("blockers").cloned().unwrap_or_else(|| Value::Array(Vec::new())),
        "inventorySha256": inventory.get("inventorySha256").and_then(Value::as_str).unwrap_or_default(),
        "sbomSha256": inventory.get("sbomSha256").and_then(Value::as_str).unwrap_or_default(),
    }))
}

pub fn inventory_sha256(entries: &[Value]) -> Result<String, EnvironmentError> {
    let text = canonical_json(&entries).map_err(|error| {
        builder_error(
            EnvironmentBlockerCode::EnvironmentLicenseUnknown,
            format!("cannot hash the license inventory: {error}"),
        )
    })?;
    Ok(sha256_text(&text))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn store_path_split_matches_python() {
        assert_eq!(
            split_store_path("/nix/store/aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa-nodejs-22.20.0"),
            ("nodejs".into(), "22.20.0".into())
        );
        assert_eq!(
            split_store_path("/nix/store/aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa-source"),
            ("source".into(), "unknown".into())
        );
    }

    #[test]
    fn uuid5_is_stable() {
        assert_eq!(
            uuid5_url("software-factory:environment:test"),
            uuid5_url("software-factory:environment:test")
        );
        assert_eq!(uuid5_url("software-factory:environment:test").len(), 36);
    }

    #[test]
    fn inventory_copy_preserves_core_shape() {
        let plan = json!({
            "licenseInventory": {
                "schemaVersion": 1,
                "policyRevision": LICENSE_POLICY_REVISION,
                "catalogSha256": "a".repeat(64),
                "profileSha256": "b".repeat(64),
                "entries": [],
                "overrides": [],
                "blockers": [],
                "inventorySha256": "c".repeat(64),
                "sbomSha256": "d".repeat(64),
            }
        });
        let inventory = license_inventory_copy(&plan).unwrap();
        assert_eq!(inventory["allowUnfree"], json!(false));
        assert_eq!(inventory["catalogSha256"], json!("a".repeat(64)));
    }
}
