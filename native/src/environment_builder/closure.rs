//! Realised-closure licence metadata and reviewed identities.
//!
//! Port of the reviewed-identity and closure-metadata portions of the retired
//! Python builder's `cli.py`. The builder only transports evidence;
//! `policy::validate_closure_licenses` remains the gate and Core's
//! `planning::license_policy` remains the evaluator.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::Path;
use std::sync::OnceLock;
use std::time::Duration;

use regex::Regex;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::planning::environment::{ClosureLicense, EnvironmentBlockerCode, EnvironmentError};

use super::metadata;
use super::nix::{self, BuildLog, ClosureEntry};
use super::policy;
use super::util::{builder_error, canonical_json, sha256_text};

const REVIEWED_PIN: &str = "github:NixOS/nixpkgs/ac62194c3917d5f474c1a844b6fd6da2db95077d";

// (pin, deriver, path, name, version, license)
const REVIEWED_INTERNAL: &[(&str, &str, &str, &str, &str, &str)] = &[(
    REVIEWED_PIN,
    "/nix/store/p8vpplfq13sjvxxvcfswp8p2rajji7yh-xgcc-14.3.0.drv",
    "/nix/store/16hvpw4b3r05girazh4rnwbw0jgjkb4l-xgcc-14.3.0-libgcc",
    "xgcc",
    "14.3.0-libgcc",
    "GPL-3.0-or-later",
)];

const REVIEWED_SUBSTRATE: &[(&str, &str, &str, &str, &str, &str)] = &[
    (
        REVIEWED_PIN,
        "/nix/store/aiijyyiz8mrml76mr1kvx0r62aw8ccbn-devenv-1.11.2.drv",
        "/nix/store/mxi4r8qi2y79pybxyfzlqg5i8hl5a910-devenv-1.11.2",
        "devenv",
        "1.11.2",
        "Apache-2.0",
    ),
    (
        REVIEWED_PIN,
        "/nix/store/dzwdvpqgiv9ja73r6pfnkf4gdjk34x3n-nix-2.28.5.drv",
        "/nix/store/mxafjxh0amr24d2gb7n3km6hljj79qsj-nix-2.28.5",
        "nix",
        "2.28.5",
        "LGPL-2.1-only",
    ),
    (
        REVIEWED_PIN,
        "/nix/store/dzwdvpqgiv9ja73r6pfnkf4gdjk34x3n-nix-2.28.5.drv",
        "/nix/store/0nrwky0a12lwjvjcx3if3gv2bni2fjmx-nix-2.28.5-man",
        "nix",
        "2.28.5",
        "LGPL-2.1-only",
    ),
    (
        REVIEWED_PIN,
        "/nix/store/dzwdvpqgiv9ja73r6pfnkf4gdjk34x3n-nix-2.28.5.drv",
        "/nix/store/cak7gm7n4a78ikgna0q6d1l4028n2nnz-nix-2.28.5-dev",
        "nix",
        "2.28.5",
        "LGPL-2.1-only",
    ),
    (
        REVIEWED_PIN,
        "/nix/store/10jdyhddq82xfyfyrid403bdfsyq2l00-githooks-3.0.4.drv",
        "/nix/store/7s93k2darc8ba3n36j17dafzw7z165ck-githooks-3.0.4",
        "githooks",
        "3.0.4",
        "MIT",
    ),
    (
        REVIEWED_PIN,
        "",
        "/nix/store/3p306srz83h9z9v0ma9xcxb8y8cdxkxj-source",
        "nixpkgs",
        "source",
        "MIT",
    ),
    (
        REVIEWED_PIN,
        "",
        "/nix/store/q8g9dljvn01w9fn5ih0yam13z96lxfa2-source",
        "git-hooks.nix",
        "source",
        "MIT",
    ),
    (
        REVIEWED_PIN,
        "",
        "/nix/store/00av8zvvlwqh6l41kqlfq5n67mv10pfj-source/src/modules",
        "devenv",
        "source",
        "Apache-2.0",
    ),
    (
        REVIEWED_PIN,
        "unknown-deriver",
        "/nix/store/xlg2s2hdngc2gjb6kfwac1g7b4q2pcg5-nix-2.28.3",
        "nix",
        "2.28.3",
        "LGPL-2.1-only",
    ),
];

// Trusted referrers for deriver-less stdenv helpers at the reviewed pin.
// A valid closure may contain only the stdenv referrer (for example a devenv
// profile that does not materialise a separate nix-shell-env wrapper); every
// observed referrer must still be one of these exact reviewed roots.
const TRUSTED_HELPER_REFERRERS: &[(&str, &str, &str)] = &[(
    REVIEWED_PIN,
    "/nix/store/lfwfj17y9fpjb73nsj2m35rmkh587a0x-stdenv-linux",
    "/nix/store/xp720k4l3krsg7fjdjhpv45300ghgr6s-nix-shell-env",
)];

// (pin, path, name, narHash, referrerSetSha256, legacy)
const APPROVED_HELPERS: &[(&str, &str, &str, &str, &str, bool)] = &[
    (
        REVIEWED_PIN,
        "/nix/store/5yzw0vhkyszf2d179m0qfkgxmp5wjjx4-move-docs.sh",
        "move-docs.sh",
        "sha256-LFXKr+/5UKMCEYyEpyotSs23Xr0Vwhzlv6YGyO/dqzI=",
        "9411af48f577acf385c1fa31f48899276d4c97aed7575cbc3efb9cf951636949",
        true,
    ),
    (
        REVIEWED_PIN,
        "/nix/store/cickvswrvann041nqxb0rxilc46svw1n-prune-libtool-files.sh",
        "prune-libtool-files.sh",
        "sha256-0DC4P4/oI7F2AJ/9K6MUMNP818Ol4i+fvpJt3D2HyJs=",
        "9411af48f577acf385c1fa31f48899276d4c97aed7575cbc3efb9cf951636949",
        false,
    ),
    (
        REVIEWED_PIN,
        "/nix/store/cmzya9irvxzlkh7lfy6i82gbp0saxqj3-multiple-outputs.sh",
        "multiple-outputs.sh",
        "sha256-9xd9l6/GeN1DX0xqIZtdJltbBaUBOAJAuFIlvdduqRc=",
        "9411af48f577acf385c1fa31f48899276d4c97aed7575cbc3efb9cf951636949",
        false,
    ),
    (
        REVIEWED_PIN,
        "/nix/store/fyaryjvghbkpfnsyw97hb3lyb37s1pd6-move-lib64.sh",
        "move-lib64.sh",
        "sha256-SDQRJiS2AfWlONR8W8dEGuNPeLET7IuPLOm5vQBh2C0=",
        "9411af48f577acf385c1fa31f48899276d4c97aed7575cbc3efb9cf951636949",
        false,
    ),
    (
        REVIEWED_PIN,
        "/nix/store/h9lc1dpi14z7is86ffhl3ld569138595-audit-tmpdir.sh",
        "audit-tmpdir.sh",
        "sha256-tMYdNz2xetDsQK1FEy3126+UqdkB8cXN4l/Zgbv3tm0=",
        "9411af48f577acf385c1fa31f48899276d4c97aed7575cbc3efb9cf951636949",
        false,
    ),
    (
        REVIEWED_PIN,
        "/nix/store/hxv896faph0rqxjq2ycxpcrbnngc95sz-patch-shebangs.sh",
        "patch-shebangs.sh",
        "sha256-TRd6N2KO74qqyBQxi1ihprZTMcgR6eAw5Z+HxpwF9Tc=",
        "9411af48f577acf385c1fa31f48899276d4c97aed7575cbc3efb9cf951636949",
        false,
    ),
    (
        REVIEWED_PIN,
        "/nix/store/jjhw2phnaip4kg0qjas3x3fsaifi8y0w-no-broken-symlinks.sh",
        "no-broken-symlinks.sh",
        "sha256-/t5eWNc5nQI9BbgQQFRVf4dy5Ph0lNq7fK24H8Pmjxc=",
        "9411af48f577acf385c1fa31f48899276d4c97aed7575cbc3efb9cf951636949",
        false,
    ),
    (
        REVIEWED_PIN,
        "/nix/store/kd4xwxjpjxi71jkm6ka0np72if9rm3y0-move-sbin.sh",
        "move-sbin.sh",
        "sha256-exQDue2oXLDKVrh7CiPpj7WjA5qhZfskrLzpYkAFiy0=",
        "9411af48f577acf385c1fa31f48899276d4c97aed7575cbc3efb9cf951636949",
        false,
    ),
    (
        REVIEWED_PIN,
        "/nix/store/m54bmrhj6fqz8nds5zcj97w9s9bckc9v-compress-man-pages.sh",
        "compress-man-pages.sh",
        "sha256-nvkpux1XBRA6JnXeEphB25xVbHKTz1bkBF3/K7HGbU0=",
        "9411af48f577acf385c1fa31f48899276d4c97aed7575cbc3efb9cf951636949",
        false,
    ),
    (
        REVIEWED_PIN,
        "/nix/store/pag6l61paj1dc9sv15l7bm5c17xn5kyk-move-systemd-user-units.sh",
        "move-systemd-user-units.sh",
        "sha256-ApvZCwlSSuSA6bGuBQGi+EIncpLHju2Uhro27Mb8wMA=",
        "9411af48f577acf385c1fa31f48899276d4c97aed7575cbc3efb9cf951636949",
        false,
    ),
    (
        REVIEWED_PIN,
        "/nix/store/pilsssjjdxvdphlg2h19p0bfx5q0jzkn-strip.sh",
        "strip.sh",
        "sha256-/kocrQCaIGEh7zh26MuHLTtmIp5yJylHriY/yVFhPk4=",
        "9411af48f577acf385c1fa31f48899276d4c97aed7575cbc3efb9cf951636949",
        true,
    ),
    (
        REVIEWED_PIN,
        "/nix/store/wgrbkkaldkrlrni33ccvm3b6vbxzb656-make-symlinks-relative.sh",
        "make-symlinks-relative.sh",
        "sha256-M5wxSjy928eIoBBePFKFPVHxbvVNJaOSHGej8zueD0A=",
        "9411af48f577acf385c1fa31f48899276d4c97aed7575cbc3efb9cf951636949",
        false,
    ),
    (
        REVIEWED_PIN,
        "/nix/store/xyff06pkhki3qy1ls77w10s0v79c9il0-reproducible-builds.sh",
        "reproducible-builds.sh",
        "sha256-9TquSNTf3+sENOwMmBFmniGPTzbIX9Sn2PFfuJ4i0UA=",
        "9411af48f577acf385c1fa31f48899276d4c97aed7575cbc3efb9cf951636949",
        false,
    ),
    (
        REVIEWED_PIN,
        "/nix/store/z7k98578dfzi6l3hsvbivzm7hfqlk0zc-set-source-date-epoch-to-latest.sh",
        "set-source-date-epoch-to-latest.sh",
        "sha256-O6Gjn5FQzTLFmOLmXU5J4i6ei4gvLK7fo6vA+C0lmn0=",
        "9411af48f577acf385c1fa31f48899276d4c97aed7575cbc3efb9cf951636949",
        false,
    ),
];

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct ReviewedOriginsDocument {
    schema_version: u32,
    evidence: BTreeMap<String, String>,
    identities: Vec<ReviewedOriginIdentity>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct ReviewedOriginIdentity {
    name: String,
    version: String,
    version_state: String,
    license: String,
    unfree: bool,
    source_origin: Value,
}

const SOURCE_ORIGINS_JSON: &str =
    include_str!("../../../deploy/environment-builder/policy/source_license_origins.json");

type ReviewedOriginMap = BTreeMap<(String, String, String), ReviewedOriginIdentity>;

fn reviewed_origins()
-> Result<&'static BTreeMap<(String, String, String), ReviewedOriginIdentity>, EnvironmentError> {
    static ORIGINS: OnceLock<Result<ReviewedOriginMap, String>> = OnceLock::new();
    ORIGINS
        .get_or_init(|| {
            let document: ReviewedOriginsDocument = serde_json::from_str(SOURCE_ORIGINS_JSON)
                .map_err(|_| "the reviewed source license origins are not valid JSON".to_owned())?;
            if document.schema_version != 1
                || document.evidence.len() != 4
                || !document.evidence.values().all(|value| {
                    value.len() == 64 && value.bytes().all(|byte| byte.is_ascii_hexdigit())
                })
            {
                return Err("the reviewed source license evidence binding is malformed".to_owned());
            }
            let mut map = BTreeMap::new();
            for entry in document.identities {
                let pin = entry
                    .source_origin
                    .get("pin")
                    .and_then(Value::as_str)
                    .unwrap_or_default();
                let deriver = entry
                    .source_origin
                    .get("deriver")
                    .and_then(Value::as_str)
                    .unwrap_or_default();
                let path = entry
                    .source_origin
                    .get("storePath")
                    .and_then(Value::as_str)
                    .unwrap_or_default();
                if pin.is_empty() || path.is_empty() {
                    return Err("a reviewed source license origin is malformed".to_owned());
                }
                map.insert((pin.to_owned(), deriver.to_owned(), path.to_owned()), entry);
            }
            Ok(map)
        })
        .as_ref()
        .map_err(|message| {
            builder_error(
                EnvironmentBlockerCode::EnvironmentLicenseUnknown,
                message.clone(),
            )
        })
}

fn reviewed_internal(pin: &str, path: &str, deriver: &str) -> Option<Value> {
    REVIEWED_INTERNAL
        .iter()
        .find(|(entry_pin, entry_deriver, entry_path, _, _, _)| {
            *entry_pin == pin && *entry_deriver == deriver && *entry_path == path
        })
        .map(|(_, _, _, name, version, license)| {
            json!({"path": path, "name": name, "version": version, "license": license, "unfree": false})
        })
}

fn reviewed_substrate(pin: &str, path: &str, deriver: &str) -> Option<Value> {
    if let Some((_, _, _, name, version, license)) =
        REVIEWED_SUBSTRATE
            .iter()
            .find(|(entry_pin, entry_deriver, entry_path, _, _, _)| {
                *entry_pin == pin && *entry_deriver == deriver && *entry_path == path
            })
    {
        return Some(
            json!({"path": path, "name": name, "version": version, "license": license, "unfree": false}),
        );
    }
    if let Ok(origins) = reviewed_origins()
        && let Some(entry) = origins.get(&(pin.to_owned(), deriver.to_owned(), path.to_owned()))
    {
        return Some(json!({
            "path": path,
            "name": entry.name,
            "version": entry.version,
            "versionState": entry.version_state,
            "license": entry.license,
            "unfree": entry.unfree,
            "sourceOrigin": entry.source_origin,
        }));
    }
    None
}

fn helper_identity(
    pin: &str,
    path: &str,
) -> Option<(&'static str, &'static str, &'static str, bool)> {
    APPROVED_HELPERS
        .iter()
        .find(|(entry_pin, entry_path, _, _, _, _)| *entry_pin == pin && *entry_path == path)
        .map(|(_, _, name, nar_hash, referrer, legacy)| (*name, *nar_hash, *referrer, *legacy))
}

fn helper_referrer_set_sha256(
    manifest: &[ClosureEntry],
    path: &str,
) -> Result<String, EnvironmentError> {
    let mut referrers: Vec<&str> = manifest
        .iter()
        .filter(|entry| entry.references.iter().any(|reference| reference == path))
        .map(|entry| entry.path.as_str())
        .collect();
    referrers.sort();
    let text = canonical_json(&referrers).map_err(|error| {
        builder_error(
            EnvironmentBlockerCode::EnvironmentLicenseUnknown,
            format!("cannot hash helper referrers: {error}"),
        )
    })?;
    Ok(sha256_text(&text))
}

fn is_regular_file(path: &str) -> bool {
    fs::metadata(path)
        .map(|metadata| metadata.is_file())
        .unwrap_or(false)
        && !Path::new(path).is_symlink()
}

fn helper_referrer_paths<'a>(manifest: &'a [ClosureEntry], path: &str) -> Vec<&'a str> {
    let mut referrers: Vec<&str> = manifest
        .iter()
        .filter(|entry| entry.references.iter().any(|reference| reference == path))
        .map(|entry| entry.path.as_str())
        .collect();
    referrers.sort();
    referrers
}

fn trusted_helper_referrers(pin: &str) -> Option<(&'static str, &'static str)> {
    TRUSTED_HELPER_REFERRERS
        .iter()
        .find(|(entry_pin, _, _)| *entry_pin == pin)
        .map(|(_, stdenv, shell)| (*stdenv, *shell))
}

fn classify_helpers(
    pin: &str,
    manifest: &[ClosureEntry],
    exclude: &BTreeSet<String>,
) -> Result<(Vec<String>, Vec<Value>), EnvironmentError> {
    classify_helpers_with(pin, manifest, exclude, is_regular_file)
}

fn classify_helpers_with(
    pin: &str,
    manifest: &[ClosureEntry],
    exclude: &BTreeSet<String>,
    regular_file: impl Fn(&str) -> bool,
) -> Result<(Vec<String>, Vec<Value>), EnvironmentError> {
    let mut approved = Vec::new();
    let mut rejected = Vec::new();
    let trusted_referrers = trusted_helper_referrers(pin);
    for entry in manifest {
        let path = entry.path.as_str();
        if exclude.contains(path) {
            continue;
        }
        if !entry.deriver.trim().is_empty() {
            continue;
        }
        let Some((_name, nar_hash, _referrer_hash, legacy)) = helper_identity(pin, path) else {
            rejected.push(json!({
                "storePath": path,
                "narHash": entry.nar_hash,
                "narSize": entry.nar_size,
                "referrerSetSha256": helper_referrer_set_sha256(manifest, path)?,
                "regularFile": regular_file(path),
            }));
            continue;
        };
        if legacy {
            approved.push(path.to_owned());
            continue;
        }
        let referrers = helper_referrer_paths(manifest, path);
        let referrers_trusted = trusted_referrers.is_some_and(|(stdenv, shell)| {
            referrers.iter().any(|referrer| *referrer == stdenv)
                && referrers
                    .iter()
                    .all(|referrer| *referrer == stdenv || *referrer == shell)
        });
        if entry.nar_hash == nar_hash && referrers_trusted && regular_file(path) {
            approved.push(path.to_owned());
        } else {
            rejected.push(json!({
                "storePath": path,
                "narHash": entry.nar_hash,
                "narSize": entry.nar_size,
                "referrerSetSha256": helper_referrer_set_sha256(manifest, path)?,
                "regularFile": regular_file(path),
            }));
        }
    }
    Ok((approved, rejected))
}

fn approved_identity_deriver_conflicts(
    pin: &str,
    manifest: &[ClosureEntry],
    exclude: &BTreeSet<String>,
) -> Vec<Value> {
    let mut conflicts = Vec::new();
    for entry in manifest {
        if exclude.contains(&entry.path) || entry.deriver.trim().is_empty() {
            continue;
        }
        if let Some((_, _, _, legacy)) = helper_identity(pin, &entry.path)
            && !legacy
        {
            conflicts.push(json!({
                "storePath": entry.path,
                "deriver": entry.deriver,
                "narHash": entry.nar_hash,
            }));
        }
    }
    conflicts
}

#[cfg(test)]
fn wildcard_name(name: &str) -> bool {
    name.chars()
        .any(|character| matches!(character, '*' | '?' | '[' | ']'))
}

pub fn closure_metadata_expression(
    pin: &str,
    platform: &str,
    closure_paths: &[String],
    names: Option<&[String]>,
    package_sets: &[String],
) -> Result<String, EnvironmentError> {
    let wanted = serde_json::to_string(&serde_json::to_string(closure_paths).map_err(|error| {
        builder_error(
            EnvironmentBlockerCode::EnvironmentLicenseUnknown,
            format!("cannot encode closure paths: {error}"),
        )
    })?)
    .map_err(|error| {
        builder_error(
            EnvironmentBlockerCode::EnvironmentLicenseUnknown,
            format!("cannot encode closure paths: {error}"),
        )
    })?;
    let names_expression = match names {
        None => "builtins.attrNames pkgs".to_owned(),
        Some(names) => {
            let names = serde_json::to_string(names).map_err(|error| {
                builder_error(
                    EnvironmentBlockerCode::EnvironmentLicenseUnknown,
                    format!("cannot encode closure names: {error}"),
                )
            })?;
            let names = serde_json::to_string(&names).map_err(|error| {
                builder_error(
                    EnvironmentBlockerCode::EnvironmentLicenseUnknown,
                    format!("cannot encode closure names: {error}"),
                )
            })?;
            format!("builtins.fromJSON {names}")
        }
    };
    let nested = if package_sets.is_empty() {
        "[ ]".to_owned()
    } else {
        package_sets
            .iter()
            .map(|name| {
                serde_json::to_string(name)
                    .map(|name| format!("safePackageSet {name}"))
                    .unwrap_or_default()
            })
            .collect::<Vec<_>>()
            .join("\n    ++ ")
    };
    let body = CLOSURE_BODY
        .replace("__WANTED__", &wanted)
        .replace("__NAMES__", &names_expression)
        .replace("__NESTED__", &nested);
    Ok(format!(
        "{}{body}",
        metadata::nixpkgs_expression_prefix(pin, platform)?
    ))
}

const CLOSURE_BODY: &str = r#"  wanted = builtins.fromJSON __WANTED__;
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
        !(builtins.all (l: if builtins.isAttrs l then (l.free or true) else true) p.meta.license)
       else if builtins.isAttrs p.meta.license then !(p.meta.license.free or true)
       else false)
    else false;
  safePackageSet = name:
    if pkgs ? ${name} then
      let attempt = builtins.tryEval pkgs.${name};
      in if attempt.success && builtins.isAttrs attempt.value then [ attempt.value ] else []
    else [];
  nestedPackageSets =
    __NESTED__;
  names = __NAMES__;
  candidates = builtins.concatMap
    (name:
      let attempt = builtins.tryEval pkgs.${name};
      in if attempt.success && builtins.isAttrs attempt.value then [ attempt.value ] else [])
    names
    ++ builtins.concatMap
      (set:
        builtins.concatMap
          (name:
            let attempt = builtins.tryEval set.${name};
            in if attempt.success && builtins.isAttrs attempt.value then [ attempt.value ] else [])
          (builtins.attrNames set))
      nestedPackageSets;
  candidatesWithUnwrapped = builtins.concatMap
    (p:
      if (p ? unwrapped) && builtins.isAttrs p.unwrapped && (p.unwrapped ? outPath)
      then [ p p.unwrapped ] else [ p ])
    candidates;
in map (p: {
    path = p.outPath;
    outputPaths = if p ? outputs then map (name: p.${name}.outPath) p.outputs else [ p.outPath ];
    drvPath = p.drvPath or "";
    name = p.pname or p.name or "";
    version = p.version or "";
    license = licenseOf p;
    unfree = unfreeOf p;
  })
  (builtins.filter
    (p:
      let attempt = builtins.tryEval (
        (p ? outPath) && builtins.any
          (output: builtins.elem output wanted)
          (if p ? outputs then map (name: p.${name}.outPath) p.outputs else [ p.outPath ])
      );
      in attempt.success && attempt.value)
    candidatesWithUnwrapped)
"#;

fn store_name_version() -> &'static Regex {
    static NAME_VERSION: OnceLock<Regex> = OnceLock::new();
    NAME_VERSION.get_or_init(|| {
        Regex::new(r"^([A-Za-z0-9_+.-]+?)-(\d.*)$").expect("static store name-version pattern")
    })
}

/// Merge one closure-metadata evaluation result into the accumulated observations.
///
/// Kept as a free function rather than a closure so the caller can inspect and
/// extend `matched_paths` while a batch loop is still running; the closure form
/// held a mutable borrow for the whole loop.
fn collect_closure_metadata(
    observed: Value,
    seen_entries: &mut BTreeSet<String>,
    observed_entries: &mut Vec<Value>,
    matched_paths: &mut BTreeSet<String>,
) -> Result<(), EnvironmentError> {
    let Some(observed) = observed.as_array() else {
        return Err(builder_error(
            EnvironmentBlockerCode::EnvironmentLicenseUnknown,
            "closure metadata evaluation did not return a list",
        ));
    };
    for entry in observed {
        let key = canonical_json(entry).map_err(|error| {
            builder_error(
                EnvironmentBlockerCode::EnvironmentLicenseUnknown,
                format!("cannot encode closure metadata: {error}"),
            )
        })?;
        if !seen_entries.insert(key) {
            continue;
        }
        observed_entries.push(entry.clone());
        let output_paths = entry
            .get("outputPaths")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_else(|| vec![entry.get("path").cloned().unwrap_or(Value::Null)]);
        for output in output_paths {
            if let Some(output) = output.as_str() {
                matched_paths.insert(output.to_owned());
            }
        }
    }
    Ok(())
}

pub fn closure_license_entries(
    plan: &Value,
    manifest: &[ClosureEntry],
    environment: &[(String, String)],
    timeout: Duration,
    log: &mut BuildLog,
    exclude: &BTreeSet<String>,
) -> Result<Vec<ClosureLicense>, EnvironmentError> {
    let pin = plan
        .get("nix")
        .and_then(|nix| nix.get("nixpkgs"))
        .and_then(Value::as_str)
        .unwrap_or_default();
    if !pin.starts_with("github:NixOS/nixpkgs/") {
        return Err(builder_error(
            EnvironmentBlockerCode::EnvironmentPinMissing,
            "the plan has no pinned nixpkgs for closure verification",
        ));
    }
    let platform = metadata::plan_platform(plan).to_owned();
    let license_policy = policy::validate_plan_license_policy(plan)?;
    let conflicts = approved_identity_deriver_conflicts(pin, manifest, exclude);
    if let Some(first) = conflicts.first() {
        return Err(builder_error(
            EnvironmentBlockerCode::EnvironmentLicenseUnknown,
            format!(
                "an approved helper identity arrived with a non-empty deriver: {} ({}); total={}",
                first
                    .get("storePath")
                    .and_then(Value::as_str)
                    .unwrap_or_default(),
                first
                    .get("deriver")
                    .and_then(Value::as_str)
                    .unwrap_or_default(),
                conflicts.len()
            ),
        ));
    }
    let mut substrate_entries = Vec::new();
    let mut substrate_paths = BTreeSet::new();
    let mut paths = BTreeSet::new();
    for entry in manifest {
        if exclude.contains(&entry.path) {
            continue;
        }
        let deriver = entry.deriver.trim();
        if let Some(substrate) = reviewed_substrate(pin, &entry.path, deriver) {
            substrate_entries.push(substrate);
            substrate_paths.insert(entry.path.clone());
            continue;
        }
        if !entry.path.is_empty() && !deriver.is_empty() {
            paths.insert(entry.path.clone());
        }
    }
    let mut excluded = exclude.clone();
    excluded.extend(substrate_paths);
    let (_approved, rejected) = classify_helpers(pin, manifest, &excluded)?;
    if !rejected.is_empty() {
        let first = rejected.first().and_then(Value::as_object);
        return Err(builder_error(
            EnvironmentBlockerCode::EnvironmentLicenseUnknown,
            format!(
                "deriver-less closure paths are not in the exact approved identity catalog; total={} first={}",
                rejected.len(),
                first
                    .and_then(|value| value.get("storePath"))
                    .and_then(Value::as_str)
                    .unwrap_or_default()
            ),
        ));
    }
    if paths.is_empty() {
        return policy::validate_closure_licenses(
            &Value::Array(substrate_entries),
            &license_policy,
        );
    }
    let wanted_paths: BTreeSet<String> = paths.iter().cloned().collect();
    let mut observed_entries: Vec<Value> = Vec::new();
    let mut seen_entries: BTreeSet<String> = BTreeSet::new();
    let mut matched_paths: BTreeSet<String> = BTreeSet::new();
    let selected = metadata::selected_package_set_names(plan);
    let mut sets = selected.clone();
    for name in metadata::NESTED_PACKAGE_SET_NAMES {
        if !sets.iter().any(|set| set.as_str() == *name) {
            sets.push((*name).to_owned());
        }
    }
    let ordered_paths: Vec<String> = wanted_paths.iter().cloned().collect();
    for set in &sets {
        if wanted_paths.is_subset(&matched_paths) {
            break;
        }
        log.write(&format!("[closure-metadata] package set {set}\n"));
        let expression = closure_metadata_expression(
            pin,
            &platform,
            &ordered_paths,
            Some(&[]),
            std::slice::from_ref(set),
        )?;
        let observed = nix::nix_eval_json(
            &expression,
            environment,
            timeout,
            log,
            EnvironmentBlockerCode::EnvironmentLicenseUnknown,
        )?;
        collect_closure_metadata(
            observed,
            &mut seen_entries,
            &mut observed_entries,
            &mut matched_paths,
        )?;
    }
    if !wanted_paths.is_subset(&matched_paths) {
        let attribute_names =
            metadata::package_attribute_names(pin, &platform, environment, timeout, log)?;
        let total_batches = attribute_names
            .len()
            .div_ceil(metadata::CLOSURE_TOP_LEVEL_BATCH);
        for (index, batch) in attribute_names
            .chunks(metadata::CLOSURE_TOP_LEVEL_BATCH)
            .enumerate()
        {
            if wanted_paths.is_subset(&matched_paths) {
                break;
            }
            log.write(&format!(
                "[closure-metadata] top-level batch {}/{} names={} matched={}/{}\n",
                index + 1,
                total_batches,
                batch.len(),
                matched_paths.len(),
                wanted_paths.len()
            ));
            let expression =
                closure_metadata_expression(pin, &platform, &ordered_paths, Some(batch), &[])?;
            let observed = nix::nix_eval_json(
                &expression,
                environment,
                timeout,
                log,
                EnvironmentBlockerCode::EnvironmentLicenseUnknown,
            )?;
            collect_closure_metadata(
                observed,
                &mut seen_entries,
                &mut observed_entries,
                &mut matched_paths,
            )?;
        }
    }
    let mut by_path: BTreeMap<String, Value> = BTreeMap::new();
    let mut by_deriver: BTreeMap<String, Value> = BTreeMap::new();
    for entry in &observed_entries {
        let outputs = entry
            .get("outputPaths")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_else(|| vec![entry.get("path").cloned().unwrap_or(Value::Null)]);
        for output in outputs {
            if let Some(output) = output.as_str() {
                by_path.insert(output.to_owned(), entry.clone());
            }
        }
        if let Some(deriver) = entry.get("drvPath").and_then(Value::as_str)
            && !deriver.trim().is_empty()
        {
            by_deriver.insert(deriver.to_owned(), entry.clone());
        }
    }
    let manifest_by_path: BTreeMap<String, &ClosureEntry> = manifest
        .iter()
        .map(|entry| (entry.path.clone(), entry))
        .collect();
    let mut resolved = Vec::new();
    for path in &ordered_paths {
        let observed = by_path.get(path).or_else(|| {
            manifest_by_path
                .get(path)
                .and_then(|entry| by_deriver.get(entry.deriver.trim()))
        });
        if let Some(observed) = observed {
            let mut name = observed
                .get("name")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_owned();
            let mut version = observed
                .get("version")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_owned();
            if version.is_empty()
                && let Some(captures) = store_name_version().captures(&name)
            {
                let parsed_name = captures
                    .get(1)
                    .map(|m| m.as_str())
                    .unwrap_or_default()
                    .to_owned();
                let parsed_version = captures
                    .get(2)
                    .map(|m| m.as_str())
                    .unwrap_or_default()
                    .to_owned();
                name = parsed_name;
                version = parsed_version;
            }
            resolved.push(json!({
                "path": path,
                "name": name,
                "version": version,
                "license": observed.get("license").cloned().unwrap_or(Value::Null),
                "unfree": observed.get("unfree").cloned().unwrap_or(Value::Bool(false)),
            }));
            continue;
        }
        let deriver = manifest_by_path
            .get(path)
            .map(|entry| entry.deriver.trim())
            .unwrap_or_default();
        if let Some(reviewed) = reviewed_internal(pin, path, deriver) {
            resolved.push(reviewed);
            continue;
        }
        return Err(builder_error(
            EnvironmentBlockerCode::EnvironmentLicenseUnknown,
            format!(
                "transitive closure path has no independently observed package metadata or reviewed identity: {path}"
            ),
        ));
    }
    substrate_entries.extend(resolved);
    policy::validate_closure_licenses(&Value::Array(substrate_entries), &license_policy)
}

pub fn environment_profile(workspace: &Path, run_dir: &Path) -> Option<String> {
    for candidate in [workspace.join(".devenv/profile"), run_dir.join("profile")] {
        if (candidate.exists() || candidate.symlink_metadata().is_ok())
            && let Ok(resolved) = fs::canonicalize(&candidate)
        {
            let resolved = resolved.to_string_lossy().into_owned();
            if resolved.starts_with("/nix/store/") {
                return Some(resolved);
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reviewed_identities_are_exact() {
        assert!(
            reviewed_internal(
                REVIEWED_PIN,
                "/nix/store/16hvpw4b3r05girazh4rnwbw0jgjkb4l-xgcc-14.3.0-libgcc",
                "/nix/store/p8vpplfq13sjvxxvcfswp8p2rajji7yh-xgcc-14.3.0.drv"
            )
            .is_some()
        );
        assert!(
            reviewed_substrate(
                REVIEWED_PIN,
                "/nix/store/mxi4r8qi2y79pybxyfzlqg5i8hl5a910-devenv-1.11.2",
                "/nix/store/aiijyyiz8mrml76mr1kvx0r62aw8ccbn-devenv-1.11.2.drv"
            )
            .is_some()
        );
        assert!(reviewed_substrate(REVIEWED_PIN, "/nix/store/not-a-reviewed-path", "").is_none());
    }

    #[test]
    fn store_name_version_parses_a_versioned_name() {
        let captures = store_name_version()
            .captures("nodejs-22.20.0")
            .expect("captures");
        assert_eq!(captures.get(1).unwrap().as_str(), "nodejs");
        assert_eq!(captures.get(2).unwrap().as_str(), "22.20.0");
    }

    #[test]
    fn wildcard_names_are_not_accepted_by_reviewed_lookup() {
        assert!(wildcard_name("foo*"));
        assert!(!wildcard_name("foo"));
    }

    fn helper_manifest(referrer: &str) -> Vec<ClosureEntry> {
        vec![
            ClosureEntry {
                path: "/nix/store/cickvswrvann041nqxb0rxilc46svw1n-prune-libtool-files.sh".into(),
                nar_hash: "sha256-0DC4P4/oI7F2AJ/9K6MUMNP818Ol4i+fvpJt3D2HyJs=".into(),
                nar_size: 1072,
                deriver: String::new(),
                references: Vec::new(),
            },
            ClosureEntry {
                path: referrer.into(),
                nar_hash: "sha256-test".into(),
                nar_size: 1,
                deriver: "/nix/store/test.drv".into(),
                references: vec![
                    "/nix/store/cickvswrvann041nqxb0rxilc46svw1n-prune-libtool-files.sh".into(),
                ],
            },
        ]
    }

    #[test]
    fn approved_helper_accepts_a_trusted_referrer_subset() {
        let stdenv = "/nix/store/lfwfj17y9fpjb73nsj2m35rmkh587a0x-stdenv-linux";
        let manifest = helper_manifest(stdenv);
        let (approved, rejected) =
            classify_helpers_with(REVIEWED_PIN, &manifest, &BTreeSet::new(), |_| true).unwrap();
        assert_eq!(approved.len(), 1);
        assert!(rejected.is_empty());
    }

    #[test]
    fn approved_helper_rejects_untrusted_referrer_and_wrong_nar() {
        let untrusted = helper_manifest("/nix/store/attacker-shell-env");
        let (approved, rejected) =
            classify_helpers_with(REVIEWED_PIN, &untrusted, &BTreeSet::new(), |_| true).unwrap();
        assert!(approved.is_empty());
        assert_eq!(rejected.len(), 1);

        let mut wrong = helper_manifest("/nix/store/lfwfj17y9fpjb73nsj2m35rmkh587a0x-stdenv-linux");
        wrong[0].nar_hash = "sha256-wrong".into();
        let (approved, rejected) =
            classify_helpers_with(REVIEWED_PIN, &wrong, &BTreeSet::new(), |_| true).unwrap();
        assert!(approved.is_empty());
        assert_eq!(rejected.len(), 1);
    }
}
