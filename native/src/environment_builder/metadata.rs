//! Package and executable metadata for the environment builder.
//!
//! Port of the package-metadata and command-availability portions of the
//! retired Python builder's `cli.py`. The Nix expression
//! reads exact metadata from the plan's pinned nixpkgs; names and attributes are
//! JSON data and are never interpolated as Nix source.

use std::collections::BTreeSet;
use std::path::Path;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::planning::environment::{
    DEFAULT_PLATFORM, EnvironmentBlockerCode, EnvironmentError, ResourceLimits,
};

use super::nix::{self, BuildLog};
use super::policy;
use super::util::builder_error;

pub const NESTED_PACKAGE_SET_NAMES: &[&str] = &[
    "python312Packages",
    "python311Packages",
    "python3Packages",
    "nodePackages",
];
pub const CLOSURE_TOP_LEVEL_BATCH: usize = 1_000;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PackageMetadata {
    pub name: String,
    pub attr: String,
    pub store_path: String,
    pub version: String,
    pub version_constraint: String,
    pub license: String,
    pub unfree: bool,
}

fn valid_version_constraint(value: &str) -> bool {
    !value.is_empty()
        && value
            .split('.')
            .all(|part| !part.is_empty() && part.bytes().all(|byte| byte.is_ascii_digit()))
}

pub fn version_constraint_matches(constraint: &str, observed: &str) -> bool {
    if !valid_version_constraint(constraint) {
        return false;
    }
    observed == constraint
        || observed
            .strip_prefix(constraint)
            .is_some_and(|suffix| suffix.starts_with('.'))
}

fn package_version_constraint(name: &str, value: &str) -> Result<String, EnvironmentError> {
    let constraint = value.to_owned();
    if constraint != constraint.trim() || !valid_version_constraint(&constraint) {
        return Err(builder_error(
            EnvironmentBlockerCode::EnvironmentPinMissing,
            format!(
                "package {name} version must be an exact version or a numeric dotted prefix constraint"
            ),
        ));
    }
    Ok(constraint)
}

fn json_string(value: &str) -> Result<String, EnvironmentError> {
    serde_json::to_string(value).map_err(|error| {
        builder_error(
            EnvironmentBlockerCode::EnvironmentPlanInvalid,
            format!("cannot encode Nix metadata input: {error}"),
        )
    })
}

pub fn nixpkgs_expression_prefix(
    nixpkgs_pin: &str,
    platform: &str,
) -> Result<String, EnvironmentError> {
    crate::runtime_config::validate_platform_token(platform).map_err(|message| {
        builder_error(EnvironmentBlockerCode::EnvironmentPlanInvalid, message)
    })?;
    let pin = json_string(nixpkgs_pin)?;
    let platform = json_string(platform)?;
    Ok(format!(
        "let\n  pkgs = import (builtins.getFlake {pin}).outPath {{ system = {platform}; }};\n  lib = pkgs.lib;\n"
    ))
}

pub(crate) fn plan_platform(plan: &Value) -> &str {
    plan.get("builder")
        .and_then(|builder| builder.get("platform"))
        .and_then(Value::as_str)
        .filter(|value| !value.is_empty())
        .unwrap_or(DEFAULT_PLATFORM)
}

pub fn package_metadata_expression(
    nixpkgs_pin: &str,
    platform: &str,
    entries: &[(String, String)],
) -> Result<String, EnvironmentError> {
    let packages: Vec<Value> = entries
        .iter()
        .map(|(name, attr)| serde_json::json!({"name": name, "attr": attr}))
        .collect();
    let packages_json = serde_json::to_string(&packages).map_err(|error| {
        builder_error(
            EnvironmentBlockerCode::EnvironmentPlanInvalid,
            format!("cannot encode package metadata input: {error}"),
        )
    })?;
    let packages_json = json_string(&packages_json)?;
    let mut expression = nixpkgs_expression_prefix(nixpkgs_pin, platform)?;
    expression.push_str(&format!(
        r#"  packages = builtins.fromJSON {packages_json};
  licenseOf = p:
    if (p ? meta) && (p.meta ? license) then
      let
        raw = if builtins.isList p.meta.license then p.meta.license else [ p.meta.license ];
        names = map (l: if builtins.isAttrs l then (l.spdxId or l.shortName or "") else "") raw;
        exceptions = builtins.filter (n: n != "" && (n == "LLVM-exception" || builtins.match ".*-exception" n != null)) names;
        bases = builtins.filter (n: n != "" && !(builtins.elem n exceptions)) names;
        rendered = map (n: if exceptions == [] then n else (n + " WITH " + builtins.head exceptions)) bases;
      in builtins.concatStringsSep " AND " rendered
    else "";
  unfreeOf = p:
    if (p ? meta) && (p.meta ? unfree) then p.meta.unfree
    else if (p ? meta) && (p.meta ? license) then
      (if builtins.isList p.meta.license then
        !(lib.all (l: if builtins.isAttrs l then (l.free or true) else true) p.meta.license)
       else if builtins.isAttrs p.meta.license then !(p.meta.license.free or true)
       else false)
    else false;
in map (entry:
  let pkg = lib.attrByPath (lib.splitString "." entry.attr) (throw "unknown package attribute") pkgs;
  in {{
    name = entry.name;
    attr = entry.attr;
    storePath = pkg.outPath;
    version = pkg.version or "";
    license = licenseOf pkg;
    unfree = unfreeOf pkg;
  }}) packages
"#
    ));
    Ok(expression)
}

pub fn package_metadata(
    nixpkgs_pin: &str,
    plan: &Value,
    environment: &[(String, String)],
    timeout: Duration,
    log: &mut BuildLog,
) -> Result<Vec<PackageMetadata>, EnvironmentError> {
    let selected = plan
        .get("packages")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    if selected.is_empty() {
        return Ok(Vec::new());
    }
    let mut entries = Vec::with_capacity(selected.len());
    let mut claims = Vec::with_capacity(selected.len());
    for package in &selected {
        let Some(package) = package.as_object() else {
            return Err(builder_error(
                EnvironmentBlockerCode::EnvironmentPlanInvalid,
                "a package entry is not an object",
            ));
        };
        policy::validate_package_source(&Value::Object(package.clone()))?;
        let name = package
            .get("name")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .trim()
            .to_owned();
        let attr = package
            .get("attr")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .trim()
            .to_owned();
        let attr = if attr.is_empty() { name.clone() } else { attr };
        entries.push((name.clone(), attr));
        claims.push((
            package_version_constraint(
                &name,
                package
                    .get("version")
                    .and_then(Value::as_str)
                    .unwrap_or_default(),
            )?,
            package
                .get("license")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_owned(),
            package
                .get("unfree")
                .and_then(Value::as_bool)
                .unwrap_or(false),
        ));
    }
    let platform = plan_platform(plan).to_owned();
    let expression = package_metadata_expression(nixpkgs_pin, &platform, &entries)?;
    let observed = nix::nix_eval_json(
        &expression,
        environment,
        timeout,
        log,
        EnvironmentBlockerCode::EnvironmentPinMissing,
    )?;
    let Some(observed) = observed.as_array() else {
        return Err(builder_error(
            EnvironmentBlockerCode::EnvironmentPlanInvalid,
            "the package metadata evaluation did not return every selected package",
        ));
    };
    if observed.len() != entries.len() {
        return Err(builder_error(
            EnvironmentBlockerCode::EnvironmentPlanInvalid,
            "the package metadata evaluation did not return every selected package",
        ));
    }
    let mut result = Vec::with_capacity(observed.len());
    for ((raw, expected), claim) in observed.iter().zip(entries.iter()).zip(claims.iter()) {
        let Some(raw) = raw.as_object() else {
            return Err(builder_error(
                EnvironmentBlockerCode::EnvironmentPlanInvalid,
                "package metadata is not an object",
            ));
        };
        let name = raw.get("name").and_then(Value::as_str).unwrap_or_default();
        let attr = raw.get("attr").and_then(Value::as_str).unwrap_or_default();
        let store_path = raw
            .get("storePath")
            .and_then(Value::as_str)
            .unwrap_or_default();
        let version = raw
            .get("version")
            .and_then(Value::as_str)
            .unwrap_or_default();
        let license = raw
            .get("license")
            .and_then(Value::as_str)
            .unwrap_or_default();
        let unfree = raw.get("unfree").and_then(Value::as_bool);
        if !store_path.starts_with("/nix/store/") || unfree.is_none() {
            return Err(builder_error(
                EnvironmentBlockerCode::EnvironmentPlanInvalid,
                "package metadata has an invalid shape",
            ));
        }
        if name != expected.0 || attr != expected.1 {
            return Err(builder_error(
                EnvironmentBlockerCode::EnvironmentPlanInvalid,
                "package metadata identity does not match the plan",
            ));
        }
        if !version_constraint_matches(&claim.0, version) {
            return Err(builder_error(
                EnvironmentBlockerCode::EnvironmentPinMissing,
                format!(
                    "package {name} version constraint {} does not match the independently observed {version}",
                    claim.0
                ),
            ));
        }
        if license != claim.1 {
            return Err(builder_error(
                EnvironmentBlockerCode::EnvironmentLicenseUnknown,
                format!(
                    "package {name} license does not match the independently observed metadata"
                ),
            ));
        }
        if unfree.unwrap_or(false) != claim.2 {
            return Err(builder_error(
                EnvironmentBlockerCode::EnvironmentUnfreeRequiresOwner,
                format!(
                    "package {name} unfree state does not match the independently observed metadata"
                ),
            ));
        }
        result.push(PackageMetadata {
            name: name.to_owned(),
            attr: attr.to_owned(),
            store_path: store_path.to_owned(),
            version: version.to_owned(),
            version_constraint: claim.0.clone(),
            license: license.to_owned(),
            unfree: unfree.unwrap_or(false),
        });
    }
    Ok(result)
}

pub fn selected_package_set_names(plan: &Value) -> Vec<String> {
    let mut selected = BTreeSet::new();
    if let Some(packages) = plan.get("packages").and_then(Value::as_array) {
        for package in packages {
            let attr = package
                .get("attr")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .trim();
            if let Some((prefix, remainder)) = attr.split_once('.')
                && !remainder.is_empty()
                && NESTED_PACKAGE_SET_NAMES.contains(&prefix)
            {
                selected.insert(prefix.to_owned());
            }
        }
    }
    if let Some(toolchains) = plan.get("toolchains").and_then(Value::as_array) {
        for toolchain in toolchains {
            let identifier = toolchain
                .get("id")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .trim()
                .to_lowercase();
            let version = toolchain
                .get("version")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .trim();
            if identifier.contains("python") {
                if version.starts_with("3.12") {
                    selected.insert("python312Packages".into());
                } else if version.starts_with("3.11") {
                    selected.insert("python311Packages".into());
                } else if version.starts_with("3.") {
                    selected.insert("python3Packages".into());
                }
            }
            if identifier == "node" || identifier == "nodejs" || identifier.contains("node") {
                selected.insert("nodePackages".into());
            }
        }
    }
    selected.into_iter().collect()
}

pub fn package_attribute_names(
    nixpkgs_pin: &str,
    platform: &str,
    environment: &[(String, String)],
    timeout: Duration,
    log: &mut BuildLog,
) -> Result<Vec<String>, EnvironmentError> {
    let mut expression = nixpkgs_expression_prefix(nixpkgs_pin, platform)?;
    expression.push_str("in builtins.attrNames pkgs");
    let observed = nix::nix_eval_json(
        &expression,
        environment,
        timeout,
        log,
        EnvironmentBlockerCode::EnvironmentBuildFailed,
    )?;
    let Some(observed) = observed.as_array() else {
        return Err(builder_error(
            EnvironmentBlockerCode::EnvironmentBuildFailed,
            "the package attribute enumeration returned an invalid list",
        ));
    };
    let mut names = Vec::with_capacity(observed.len());
    for name in observed {
        let Some(name) = name.as_str() else {
            return Err(builder_error(
                EnvironmentBlockerCode::EnvironmentBuildFailed,
                "the package attribute enumeration returned an invalid list",
            ));
        };
        names.push(name.to_owned());
    }
    Ok(names)
}

pub fn verify_command_executables(
    workspace: &Path,
    cache: &Path,
    plan: &Value,
    offline: bool,
    resources: &ResourceLimits,
    timeout: Duration,
    proxy: Option<&str>,
) -> Result<(), EnvironmentError> {
    let Some(commands) = plan.get("commands").and_then(Value::as_object) else {
        return Err(builder_error(
            EnvironmentBlockerCode::EnvironmentPlanInvalid,
            "plan commands are not an object",
        ));
    };
    let mut checked = BTreeSet::new();
    let mut names: Vec<&String> = commands.keys().collect();
    names.sort();
    for name in names {
        let Some(command) = commands.get(name).and_then(Value::as_object) else {
            return Err(builder_error(
                EnvironmentBlockerCode::EnvironmentPlanInvalid,
                format!("command {name} is not an object"),
            ));
        };
        let Some(argv) = command.get("argv").and_then(Value::as_array) else {
            return Err(builder_error(
                EnvironmentBlockerCode::EnvironmentPlanInvalid,
                format!("command {name} has no argv vector"),
            ));
        };
        let Some(executable) = argv.first().and_then(Value::as_str) else {
            return Err(builder_error(
                EnvironmentBlockerCode::EnvironmentPlanInvalid,
                format!("command {name} has no argv vector"),
            ));
        };
        if checked.contains(executable) {
            continue;
        }
        if executable.is_empty() || executable.contains('/') || executable.contains('\\') {
            return Err(builder_error(
                EnvironmentBlockerCode::EnvironmentPlanInvalid,
                format!("command {name} must name a bounded executable without a path"),
            ));
        }
        checked.insert(executable.to_owned());
        let (available, detail) = nix::check_command_available(
            workspace,
            cache,
            executable,
            offline,
            resources,
            timeout.min(Duration::from_secs(120)),
            proxy,
        )?;
        if !available {
            return Err(builder_error(
                EnvironmentBlockerCode::EnvironmentPlanInvalid,
                format!(
                    "command {name} executable {executable:?} is not provided by the realised environment: {detail}"
                ),
            ));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn version_constraints_match_only_at_a_dot_boundary() {
        assert!(version_constraint_matches("22", "22.20.0"));
        assert!(version_constraint_matches("22.20", "22.20.0"));
        assert!(version_constraint_matches("22.20.0", "22.20.0"));
        assert!(!version_constraint_matches("22.2", "22.20.0"));
        assert!(!version_constraint_matches("^22", "22.20.0"));
    }

    #[test]
    fn license_expression_binds_spdx_exceptions_with_with() {
        let expression = package_metadata_expression(
            "github:NixOS/nixpkgs/ac62194c3917d5f474c1a844b6fd6da2db95077d",
            "x86_64-linux",
            &[("llvm".into(), "llvm".into())],
        )
        .unwrap();
        assert!(expression.contains("WITH "));
        assert!(expression.contains("LLVM-exception"));
    }

    #[test]
    fn selected_sets_follow_packages_and_toolchains() {
        let plan = serde_json::json!({
            "packages": [
                {"attr": "python312Packages.fastapi"},
                {"attr": "nodejs_22"},
            ],
            "toolchains": [
                {"id": "rust", "version": "1.90.0"},
            ],
        });
        assert_eq!(
            selected_package_set_names(&plan),
            vec!["python312Packages".to_owned()]
        );
    }
}
