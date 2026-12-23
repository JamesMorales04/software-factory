//! Deterministic policy validation for one frozen environment build.
//!
//! Behavior-preserving port of the retired Python builder's `policy.py`.
//! Everything is fail-closed: a missing pin, unpinned input, forbidden Nix construct,
//! secret-shaped value, unfree package or sandbox/network disagreement is a
//! typed blocker. The builder never falls back to a host or language image.
//!
//! Licence classification/context verdicts reuse Core's
//! `planning::license_policy`; the reviewed source-origin table is the same
//! compiled asset. The builder transports evidence and never grants authority.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::Path;
use std::sync::OnceLock;

use base64::Engine as _;
use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::planning::environment::{
    BuildNetwork, ClosureLicense, EnvironmentBlockerCode, EnvironmentError, FetchNetwork,
    LicenseEntry, LicenseVersionState, NetworkPolicy, ResourceLimits, SourceLicenseOrigin,
    is_substrate_license_entry, license_entries_sha256,
};
use crate::planning::license_policy::{
    LicenseContext, LicenseDecision, LicensePolicySnapshot, default_catalog,
    default_catalog_sha256, evaluate, policy_sha256,
};

use super::request::BuilderRequest;
use super::util::{
    BUILDER_POLICY_REVISION, LICENSE_POLICY_REVISION, SCHEMA_VERSION, bounded_text, builder_error,
    is_digest, is_git_revision, is_sha256, safe_relative_path, secret_patterns, sha256_bytes,
    sha256_json,
};

pub const MAX_ENVIRONMENT_FILES: usize = 64;
pub const MAX_ENVIRONMENT_FILE_BYTES: usize = 512 * 1024;
pub const MAX_PACKAGES: usize = 512;
pub const MAX_INPUTS: usize = 64;
pub const MAX_ARGV: usize = 64;
pub const MAX_ARG_CHARS: usize = 2_000;
const MIN_CPU: i64 = 1;
const MAX_CPU: i64 = 16;
const MIN_MEMORY_MIB: i64 = 512;
const MAX_MEMORY_MIB: i64 = 65_536;
const MIN_DISK_MIB: i64 = 1_024;
const MAX_DISK_MIB: i64 = 262_144;
const MIN_PIDS: i64 = 64;
const MAX_PIDS: i64 = 4_096;
const MIN_TIMEOUT_SECS: i64 = 30;
const MAX_TIMEOUT_SECS: i64 = 7_200;
pub const NIXPKGS_PREFIX: &str = "github:NixOS/nixpkgs/";
const MAX_CLOSURE_PACKAGES: usize = 4_096;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EnvironmentFile {
    pub path: String,
    pub sha256: String,
    pub origin: String,
    pub content: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BuilderCheck {
    pub check_id: String,
    pub description: String,
    pub argv: Vec<String>,
    pub cwd: String,
    pub timeout_secs: u32,
    pub expect_exit: i32,
}

fn require_mapping<'a>(value: &'a Value, label: &str) -> Result<&'a Value, EnvironmentError> {
    if value.is_object() {
        Ok(value)
    } else {
        Err(builder_error(
            EnvironmentBlockerCode::EnvironmentSpecInvalid,
            format!("{label} must be an object"),
        ))
    }
}

fn require_list<'a>(value: &'a Value, label: &str) -> Result<&'a Vec<Value>, EnvironmentError> {
    value.as_array().ok_or_else(|| {
        builder_error(
            EnvironmentBlockerCode::EnvironmentSpecInvalid,
            format!("{label} must be an array"),
        )
    })
}

fn require_str(
    value: Option<&Value>,
    label: &str,
    limit: usize,
) -> Result<String, EnvironmentError> {
    let Some(value) = value else {
        return Err(builder_error(
            EnvironmentBlockerCode::EnvironmentSpecInvalid,
            format!("{label}: expected a string"),
        ));
    };
    let Some(text) = value.as_str() else {
        return Err(builder_error(
            EnvironmentBlockerCode::EnvironmentSpecInvalid,
            format!("{label}: expected a string"),
        ));
    };
    bounded_text(text, limit).map_err(|error| {
        builder_error(
            EnvironmentBlockerCode::EnvironmentSpecInvalid,
            format!("{label}: {error}"),
        )
    })
}

fn require_bool(value: Option<&Value>, label: &str) -> Result<bool, EnvironmentError> {
    value.and_then(Value::as_bool).ok_or_else(|| {
        builder_error(
            EnvironmentBlockerCode::EnvironmentSpecInvalid,
            format!("{label} must be a boolean"),
        )
    })
}

fn require_int(value: Option<&Value>, label: &str) -> Result<i64, EnvironmentError> {
    value.and_then(Value::as_i64).ok_or_else(|| {
        builder_error(
            EnvironmentBlockerCode::EnvironmentSpecInvalid,
            format!("{label} must be an integer"),
        )
    })
}

fn get_str(value: &Value, key: &str) -> String {
    value
        .get(key)
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_owned()
}

pub fn validate_resources(value: &Value) -> Result<ResourceLimits, EnvironmentError> {
    let resources = require_mapping(value, "resources")?;
    let cpu = require_int(resources.get("cpu"), "resources.cpu")?;
    let memory = require_int(resources.get("memoryMiB"), "resources.memoryMiB")?;
    let disk = require_int(resources.get("diskMiB"), "resources.diskMiB")?;
    let pids = require_int(resources.get("pids"), "resources.pids")?;
    let timeout = require_int(resources.get("timeoutSecs"), "resources.timeoutSecs")?;
    if !(MIN_CPU..=MAX_CPU).contains(&cpu)
        || !(MIN_MEMORY_MIB..=MAX_MEMORY_MIB).contains(&memory)
        || !(MIN_DISK_MIB..=MAX_DISK_MIB).contains(&disk)
        || !(MIN_PIDS..=MAX_PIDS).contains(&pids)
        || !(MIN_TIMEOUT_SECS..=MAX_TIMEOUT_SECS).contains(&timeout)
    {
        return Err(builder_error(
            EnvironmentBlockerCode::EnvironmentResourceLimit,
            "CPU, memory, disk, PID or wall-clock bound is outside the supported policy",
        ));
    }
    Ok(ResourceLimits {
        cpu: cpu as u16,
        memory_mib: memory as u32,
        disk_mib: disk as u32,
        pids: pids as u32,
        timeout_secs: timeout as u32,
    })
}

pub fn validate_network(value: &Value) -> Result<NetworkPolicy, EnvironmentError> {
    let network = require_mapping(value, "network")?;
    let build = require_str(network.get("build"), "network.build", 2_000)?;
    let fetch = require_str(network.get("fetch"), "network.fetch", 2_000)?;
    if build != "NONE" {
        return Err(builder_error(
            EnvironmentBlockerCode::EnvironmentNetworkDenied,
            "the build/evaluation network must be NONE",
        ));
    }
    if fetch != "BROKER" {
        return Err(builder_error(
            EnvironmentBlockerCode::EnvironmentNetworkDenied,
            "package acquisition must use the broker",
        ));
    }
    let entries: &[Value] = match network.get("fetchAllowlist") {
        Some(value) => require_list(value, "network.fetchAllowlist")?,
        None => &[],
    };
    if entries.len() > 32 {
        return Err(builder_error(
            EnvironmentBlockerCode::EnvironmentNetworkDenied,
            "fetch allowlist is missing or exceeds its bound",
        ));
    }
    let mut cleaned = Vec::with_capacity(entries.len());
    for entry in entries {
        let entry = require_str(Some(entry), "network.fetchAllowlist entry", 256)?;
        if entry.contains('*')
            || entry.contains('@')
            || entry.chars().any(char::is_whitespace)
            || !(entry.starts_with("https://") || entry.starts_with("github:"))
        {
            return Err(builder_error(
                EnvironmentBlockerCode::EnvironmentNetworkDenied,
                "fetch allowlist entries must be credential-free HTTPS or pinned GitHub sources",
            ));
        }
        cleaned.push(entry);
    }
    Ok(NetworkPolicy {
        build: BuildNetwork::None,
        fetch: FetchNetwork::Broker,
        fetch_allowlist: cleaned,
    })
}

fn approved_fetch_network(network: &str) -> bool {
    const APPROVED: &[&str] = &[
        "none",
        "factory-egress",
        "factory-deps-egress",
        "factory-egress-internal",
        "software-factory_factory-egress",
        "software-factory_factory-deps-egress",
    ];
    APPROVED.contains(&network) || broker_fetch_network().is_match(network)
}

fn broker_fetch_network() -> &'static Regex {
    static NETWORK: OnceLock<Regex> = OnceLock::new();
    NETWORK.get_or_init(|| {
        Regex::new(r"^factory-env-egress-[1-9][0-9]?$").expect("static broker network pattern")
    })
}

fn proxy_pattern() -> &'static Regex {
    static PROXY: OnceLock<Regex> = OnceLock::new();
    PROXY.get_or_init(|| Regex::new(r"^https?://[^@\s]+$").expect("static proxy pattern"))
}

pub fn validate_fetch_policy(
    request: &BuilderRequest,
    plan: &Value,
    phase: &str,
) -> Result<(), EnvironmentError> {
    let network = match &request.fetch_network {
        None => "none".to_owned(),
        Some(Value::String(value)) => value.clone(),
        Some(value) => {
            return Err(builder_error(
                EnvironmentBlockerCode::EnvironmentNetworkDenied,
                format!("fetch network {value} is not approved"),
            ));
        }
    };
    let network = network.as_str();
    if !approved_fetch_network(network) {
        return Err(builder_error(
            EnvironmentBlockerCode::EnvironmentNetworkDenied,
            format!("fetch network {network:?} is not approved"),
        ));
    }
    if phase != "fetch" && phase != "resolve" {
        if network != "none" {
            return Err(builder_error(
                EnvironmentBlockerCode::EnvironmentNetworkDenied,
                format!("{phase} must run with network none"),
            ));
        }
        return Ok(());
    }
    if network == "none" {
        return Ok(());
    }
    let proxy = request.fetch_proxy.as_deref();
    let Some(proxy) = proxy else {
        return Err(builder_error(
            EnvironmentBlockerCode::EnvironmentNetworkDenied,
            "fetch requires a credential-free HTTP(S) broker proxy",
        ));
    };
    if !proxy_pattern().is_match(proxy) || proxy.contains('@') {
        return Err(builder_error(
            EnvironmentBlockerCode::EnvironmentNetworkDenied,
            "fetch requires a credential-free HTTP(S) broker proxy",
        ));
    }
    let Some(policy) = request.fetch_policy.as_ref() else {
        return Err(builder_error(
            EnvironmentBlockerCode::EnvironmentNetworkDenied,
            "the fetch proxy is not backed by broker allowlist enforcement",
        ));
    };
    if policy.get("enforcedBy").and_then(Value::as_str) != Some("broker") {
        return Err(builder_error(
            EnvironmentBlockerCode::EnvironmentNetworkDenied,
            "the fetch proxy is not backed by broker allowlist enforcement",
        ));
    }
    let expected_value = plan
        .get("network")
        .and_then(|network| network.get("fetchAllowlist"))
        .cloned()
        .unwrap_or_else(|| Value::Array(Vec::new()));
    let expected_list = require_list(&expected_value, "plan.network.fetchAllowlist")?;
    let mut expected = Vec::with_capacity(expected_list.len());
    for entry in expected_list {
        expected.push(require_str(
            Some(entry),
            "plan.network.fetchAllowlist entry",
            256,
        )?);
    }
    expected.sort();
    let actual_value = policy.get("allowlist").cloned().unwrap_or(Value::Null);
    let actual_list = actual_value.as_array().ok_or_else(|| {
        builder_error(
            EnvironmentBlockerCode::EnvironmentNetworkDenied,
            "the broker allowlist does not match the frozen plan allowlist",
        )
    })?;
    let mut actual: Vec<String> = actual_list
        .iter()
        .map(|entry| entry.as_str().unwrap_or_default().to_owned())
        .collect();
    actual.sort();
    if actual != expected {
        return Err(builder_error(
            EnvironmentBlockerCode::EnvironmentNetworkDenied,
            "the broker allowlist does not match the frozen plan allowlist",
        ));
    }
    Ok(())
}

pub fn validate_sandbox(value: &Value) -> Result<(), EnvironmentError> {
    let sandbox = require_mapping(value, "nix.sandbox")?;
    let host_mounts: &[Value] = match sandbox.get("hostMounts") {
        Some(value) => require_list(value, "nix.sandbox.hostMounts")?,
        None => &[],
    };
    let host_sockets: &[Value] = match sandbox.get("hostSockets") {
        Some(value) => require_list(value, "nix.sandbox.hostSockets")?,
        None => &[],
    };
    let sandbox_enabled = require_bool(sandbox.get("sandbox"), "nix.sandbox.sandbox")?;
    let impure = require_bool(sandbox.get("impure"), "nix.sandbox.impure")?;
    let privileged = require_bool(sandbox.get("privileged"), "nix.sandbox.privileged")?;
    let host_network = require_bool(sandbox.get("hostNetwork"), "nix.sandbox.hostNetwork")?;
    if !sandbox_enabled
        || impure
        || privileged
        || host_network
        || !host_mounts.is_empty()
        || !host_sockets.is_empty()
    {
        return Err(builder_error(
            EnvironmentBlockerCode::EnvironmentSandboxDenied,
            "the builder must run with sandbox=true, impure=false, no host mount, socket, privilege or host network",
        ));
    }
    Ok(())
}

fn validate_nixpkgs_pin(plan: &Value) -> Result<(), EnvironmentError> {
    let null = Value::Null;
    let nix = require_mapping(plan.get("nix").unwrap_or(&null), "plan.nix")?;
    let nixpkgs = require_str(nix.get("nixpkgs"), "plan.nix.nixpkgs", 256)?;
    let pin = nixpkgs
        .strip_prefix(NIXPKGS_PREFIX)
        .and_then(|rest| rest.split('?').next());
    if pin.is_none_or(|pin| !is_git_revision(pin)) {
        return Err(builder_error(
            EnvironmentBlockerCode::EnvironmentPinMissing,
            "nixpkgs must be pinned as github:NixOS/nixpkgs/<exact-revision>",
        ));
    }
    Ok(())
}

fn is_identifier_char(character: char) -> bool {
    character.is_ascii()
        && (character.is_ascii_alphanumeric() || matches!(character, '_' | '-' | '\''))
}

fn config_assignment_offsets(chars: &[char]) -> Vec<usize> {
    let mut offsets = Vec::new();
    let mut index = 0;
    let mut in_string = false;
    let mut escaped = false;
    while index < chars.len() {
        let character = chars[index];
        if in_string {
            if escaped {
                escaped = false;
            } else if character == '\\' {
                escaped = true;
            } else if character == '"' {
                in_string = false;
            }
            index += 1;
            continue;
        }
        if character == '"' {
            in_string = true;
            index += 1;
            continue;
        }
        if chars[index..].starts_with(&['c', 'o', 'n', 'f', 'i', 'g'])
            && (index == 0 || !is_identifier_char(chars[index - 1]))
        {
            let boundary = index + "config".len();
            if boundary >= chars.len() || !is_identifier_char(chars[boundary]) {
                let mut cursor = boundary;
                while cursor < chars.len() && chars[cursor].is_whitespace() {
                    cursor += 1;
                }
                if cursor < chars.len() && chars[cursor] == '=' {
                    offsets.push(cursor + 1);
                }
            }
        }
        index += 1;
    }
    offsets
}

fn expression_end(chars: &[char], start: usize) -> usize {
    let mut depth = 0i32;
    let mut in_string = false;
    let mut escaped = false;
    let mut seen = false;
    let mut index = start;
    while index < chars.len() {
        let character = chars[index];
        if in_string {
            if escaped {
                escaped = false;
            } else if character == '\\' {
                escaped = true;
            } else if character == '"' {
                in_string = false;
            }
            index += 1;
            continue;
        }
        if character == '"' {
            in_string = true;
            seen = true;
            index += 1;
            continue;
        }
        if matches!(character, '(' | '[' | '{') {
            depth += 1;
            seen = true;
            index += 1;
            continue;
        }
        if matches!(character, ')' | ']' | '}') {
            if depth == 0 {
                return index;
            }
            depth -= 1;
            if depth == 0 {
                return index + 1;
            }
            index += 1;
            continue;
        }
        if depth == 0 && seen && matches!(character, ',' | ';') {
            return index;
        }
        if depth == 0 && character == '}' {
            return index;
        }
        if !character.is_whitespace() {
            seen = true;
        }
        index += 1;
    }
    chars.len()
}

fn matching_delimiter(chars: &[char], start: usize) -> Option<usize> {
    let opening = *chars.get(start)?;
    let closing = match opening {
        '(' => ')',
        '[' => ']',
        '{' => '}',
        _ => return None,
    };
    let mut depth = 0i32;
    let mut in_string = false;
    let mut escaped = false;
    let mut index = start;
    while index < chars.len() {
        let character = chars[index];
        if in_string {
            if escaped {
                escaped = false;
            } else if character == '\\' {
                escaped = true;
            } else if character == '"' {
                in_string = false;
            }
            index += 1;
            continue;
        }
        if character == '"' {
            in_string = true;
            index += 1;
            continue;
        }
        if character == opening {
            depth += 1;
        } else if character == closing {
            depth -= 1;
            if depth == 0 {
                return Some(index);
            }
        }
        index += 1;
    }
    None
}

fn strip_outer_parens(chars: &[char]) -> Vec<char> {
    let mut start = 0usize;
    let mut end = chars.len();
    loop {
        while start < end && chars[start].is_whitespace() {
            start += 1;
        }
        while end > start && chars[end - 1].is_whitespace() {
            end -= 1;
        }
        if start < end
            && chars[start] == '('
            && matching_delimiter(&chars[..end], start) == Some(end - 1)
        {
            start += 1;
            end -= 1;
            continue;
        }
        break;
    }
    chars[start..end].to_vec()
}

fn is_literal_attrset(chars: &[char]) -> bool {
    let trimmed = strip_outer_parens(chars);
    !trimmed.is_empty()
        && trimmed[0] == '{'
        && matching_delimiter(&trimmed, 0) == Some(trimmed.len() - 1)
}

fn split_top_level_merges(chars: &[char]) -> Vec<Vec<char>> {
    let mut parts = Vec::new();
    let mut start = 0usize;
    let mut depth = 0i32;
    let mut in_string = false;
    let mut escaped = false;
    let mut index = 0usize;
    while index < chars.len() {
        let character = chars[index];
        if in_string {
            if escaped {
                escaped = false;
            } else if character == '\\' {
                escaped = true;
            } else if character == '"' {
                in_string = false;
            }
            index += 1;
            continue;
        }
        if character == '"' {
            in_string = true;
            index += 1;
            continue;
        }
        if matches!(character, '(' | '[' | '{') {
            depth += 1;
        } else if matches!(character, ')' | ']' | '}') {
            depth -= 1;
        } else if depth == 0
            && character == '/'
            && index + 1 < chars.len()
            && chars[index + 1] == '/'
        {
            parts.push(chars[start..index].to_vec());
            start = index + 2;
            index += 1;
        }
        index += 1;
    }
    parts.push(chars[start..].to_vec());
    parts
}

fn contains_dynamic_key(part: &[char]) -> bool {
    part.windows(3)
        .any(|window| window == ['"', '$', '{'].as_slice())
}

pub fn reject_dynamic_config_ast(ast: &str, filename: &str) -> Result<(), EnvironmentError> {
    let chars: Vec<char> = ast.chars().collect();
    let mut search_from = 0usize;
    loop {
        let offsets: Vec<usize> = config_assignment_offsets(&chars)
            .into_iter()
            .filter(|offset| *offset >= search_from)
            .collect();
        let Some(start) = offsets.first().copied() else {
            return Ok(());
        };
        let end = expression_end(&chars, start);
        let expression = strip_outer_parens(&chars[start..end]);
        let parts = split_top_level_merges(&expression);
        if parts.iter().any(|part| !is_literal_attrset(part)) {
            return Err(builder_error(
                EnvironmentBlockerCode::EnvironmentSandboxDenied,
                format!(
                    "{filename} uses a non-literal nixpkgs config expression; use a literal attrset or a merge of literal attrsets"
                ),
            ));
        }
        if parts.iter().any(|part| contains_dynamic_key(part)) {
            return Err(builder_error(
                EnvironmentBlockerCode::EnvironmentSandboxDenied,
                format!("{filename} uses a dynamic attribute key in nixpkgs config"),
            ));
        }
        search_from = if end > start { end } else { start + 1 };
    }
}

fn argument_span(chars: &[char], start: usize) -> usize {
    let mut index = start;
    while index < chars.len() && chars[index].is_whitespace() {
        index += 1;
    }
    if index >= chars.len() {
        return index;
    }
    if matches!(chars[index], '(' | '[' | '{') {
        return matching_delimiter(chars, index)
            .map(|closing| closing + 1)
            .unwrap_or(chars.len());
    }
    while index < chars.len()
        && !chars[index].is_whitespace()
        && !matches!(chars[index], ')' | ']' | '}' | ',' | ';')
    {
        index += 1;
    }
    index
}

pub fn reject_computed_nixpkgs_import(ast: &str, filename: &str) -> Result<(), EnvironmentError> {
    static IMPORT_ALIAS: OnceLock<Regex> = OnceLock::new();
    let alias = IMPORT_ALIAS.get_or_init(|| {
        Regex::new(r"\bimport\s*(?:;|\bin\b)").expect("static import alias pattern")
    });
    if alias.is_match(ast) {
        return Err(builder_error(
            EnvironmentBlockerCode::EnvironmentSandboxDenied,
            format!(
                "{filename} aliases import; committed Nix may only call import nixpkgs directly"
            ),
        ));
    }
    let chars: Vec<char> = ast.chars().collect();
    let mut index = 0usize;
    let mut in_string = false;
    let mut escaped = false;
    while index < chars.len() {
        let character = chars[index];
        if in_string {
            if escaped {
                escaped = false;
            } else if character == '\\' {
                escaped = true;
            } else if character == '"' {
                in_string = false;
            }
            index += 1;
            continue;
        }
        if character == '"' {
            in_string = true;
            index += 1;
            continue;
        }
        if chars[index..].starts_with(&['i', 'm', 'p', 'o', 'r', 't'])
            && (index == 0 || !is_identifier_char(chars[index - 1]))
        {
            let boundary = index + "import".len();
            if boundary < chars.len() && is_identifier_char(chars[boundary]) {
                index += 1;
                continue;
            }
            let mut cursor = boundary;
            while cursor < chars.len() && chars[cursor].is_whitespace() {
                cursor += 1;
            }
            if !chars[cursor..].starts_with(&['n', 'i', 'x', 'p', 'k', 'g', 's']) {
                index += 1;
                continue;
            }
            let target_end = cursor + "nixpkgs".len();
            if target_end < chars.len() && is_identifier_char(chars[target_end]) {
                index += 1;
                continue;
            }
            let mut argument_start = target_end;
            while argument_start < chars.len() && chars[argument_start].is_whitespace() {
                argument_start += 1;
            }
            if argument_start >= chars.len()
                || matches!(chars[argument_start], ')' | ']' | ',' | ';')
            {
                index = target_end;
                continue;
            }
            let argument_end = argument_span(&chars, argument_start);
            let argument = strip_outer_parens(&chars[argument_start..argument_end]);
            let parts = split_top_level_merges(&argument);
            if parts.iter().any(|part| !is_literal_attrset(part)) {
                return Err(builder_error(
                    EnvironmentBlockerCode::EnvironmentSandboxDenied,
                    format!(
                        "{filename} passes a non-literal/aliased argument to import nixpkgs; use a literal attrset or a merge of literal attrsets"
                    ),
                ));
            }
            if parts.iter().any(|part| contains_dynamic_key(part)) {
                return Err(builder_error(
                    EnvironmentBlockerCode::EnvironmentSandboxDenied,
                    format!(
                        "{filename} uses a dynamic attribute name in the import nixpkgs argument"
                    ),
                ));
            }
            index = argument_end;
            continue;
        }
        index += 1;
    }
    Ok(())
}

pub fn validate_nix_config_ast(files: &[EnvironmentFile]) -> Result<(), EnvironmentError> {
    for file in files {
        if !file.path.ends_with(".nix") {
            continue;
        }
        let ast = super::nix::nix_parse(
            &file.content,
            &file.path,
            std::time::Duration::from_secs(60),
        )?;
        reject_dynamic_config_ast(&ast, &file.path)?;
        reject_computed_nixpkgs_import(&ast, &file.path)?;
    }
    Ok(())
}

pub fn validate_resolution_plan(
    plan: &Value,
    source_workspace: &Path,
    descriptor_image: &str,
    descriptor_digest: &str,
    descriptor_platform: &str,
) -> Result<(Value, Vec<EnvironmentFile>, ResourceLimits), EnvironmentError> {
    let null = Value::Null;
    let plan = require_mapping(plan, "plan")?.clone();
    if require_int(plan.get("schemaVersion"), "plan.schemaVersion")? != i64::from(SCHEMA_VERSION) {
        return Err(builder_error(
            EnvironmentBlockerCode::EnvironmentSpecInvalid,
            "unsupported environment plan schema version",
        ));
    }
    let status = require_str(plan.get("status"), "plan.status", 32)?;
    if !matches!(
        status.as_str(),
        "CORE_VALIDATED" | "LEAD_APPROVED" | "FROZEN"
    ) {
        return Err(builder_error(
            EnvironmentBlockerCode::EnvironmentNotFrozen,
            "the environment plan is not validated for resolution",
        ));
    }
    for field in ["planId", "projectId", "requestId", "actionId", "baseCommit"] {
        require_str(plan.get(field), &format!("plan.{field}"), 200)?;
    }
    require_str(plan.get("planSha256"), "plan.planSha256", 64).and_then(|value| {
        if is_sha256(&value) {
            Ok(())
        } else {
            Err(builder_error(
                EnvironmentBlockerCode::EnvironmentSpecInvalid,
                "plan.planSha256 must be SHA-256",
            ))
        }
    })?;
    if !matches!(
        require_str(plan.get("source"), "plan.source", 32)?.as_str(),
        "GENERATED" | "PROJECT_COMMITTED"
    ) {
        return Err(builder_error(
            EnvironmentBlockerCode::EnvironmentPlanInvalid,
            "the environment plan source is invalid",
        ));
    }
    let builder = require_mapping(plan.get("builder").unwrap_or(&null), "plan.builder")?;
    let image = require_str(builder.get("image"), "plan.builder.image", 512)?;
    let digest = require_str(builder.get("digest"), "plan.builder.digest", 71)?;
    let platform = require_str(builder.get("platform"), "plan.builder.platform", 64)?;
    crate::runtime_config::validate_platform_token(&platform).map_err(|message| {
        builder_error(
            EnvironmentBlockerCode::EnvironmentUnsupported,
            format!("plan builder platform is invalid: {message}"),
        )
    })?;
    let policy_revision = require_str(
        builder.get("policyRevision"),
        "plan.builder.policyRevision",
        128,
    )?;
    if image != descriptor_image {
        return Err(builder_error(
            EnvironmentBlockerCode::EnvironmentHashMismatch,
            "the plan builder image does not match the descriptor",
        ));
    }
    if digest != descriptor_digest {
        return Err(builder_error(
            EnvironmentBlockerCode::EnvironmentHashMismatch,
            "the plan builder digest does not match the descriptor",
        ));
    }
    if !descriptor_platform.is_empty() && platform != descriptor_platform {
        return Err(builder_error(
            EnvironmentBlockerCode::EnvironmentHashMismatch,
            "the plan builder platform does not match the descriptor",
        ));
    }
    if policy_revision != BUILDER_POLICY_REVISION {
        return Err(builder_error(
            EnvironmentBlockerCode::EnvironmentHashMismatch,
            "the plan builder policy revision is unsupported",
        ));
    }
    validate_nixpkgs_pin(&plan)?;
    validate_plan_license_policy(&plan)?;
    let nix = plan.get("nix").unwrap_or(&null);
    if require_bool(nix.get("allowUnfree"), "plan.nix.allowUnfree")? {
        return Err(builder_error(
            EnvironmentBlockerCode::EnvironmentLicenseDenied,
            "the Nix global allowUnfree switch must remain false",
        ));
    }
    validate_sandbox(nix.get("sandbox").unwrap_or(&null))?;
    let resources = validate_resources(plan.get("resources").unwrap_or(&null))?;
    validate_network(plan.get("network").unwrap_or(&null))?;
    if let Some(packages) = plan.get("packages") {
        for package in require_list(packages, "plan.packages")? {
            let package = require_mapping(package, "plan.packages entry")?;
            validate_package_source(package)?;
        }
    }
    let files = validate_environment_files(&plan, source_workspace)?;
    validate_workspace_environment_overrides(source_workspace)?;
    validate_workspace_paths(source_workspace)?;
    validate_nix_constructs(&files)?;
    validate_secrets(&files, &std::env::vars().collect::<Vec<_>>())?;
    Ok((plan, files, resources))
}

pub fn validate_spec_and_plan(
    spec: &Value,
    plan: &Value,
    actual_nix_version: &str,
    actual_devenv_version: &str,
    descriptor_image: &str,
    descriptor_digest: &str,
    descriptor_platform: &str,
) -> Result<(Value, Value), EnvironmentError> {
    let null = Value::Null;
    let spec = require_mapping(spec, "spec")?.clone();
    let plan = require_mapping(plan, "plan")?.clone();
    if require_int(spec.get("schemaVersion"), "spec.schemaVersion")? != i64::from(SCHEMA_VERSION)
        || require_int(plan.get("schemaVersion"), "plan.schemaVersion")?
            != i64::from(SCHEMA_VERSION)
    {
        return Err(builder_error(
            EnvironmentBlockerCode::EnvironmentSpecInvalid,
            "unsupported environment spec or plan schema version",
        ));
    }
    if require_str(spec.get("status"), "spec.status", 2_000)? != "FROZEN" {
        return Err(builder_error(
            EnvironmentBlockerCode::EnvironmentNotFrozen,
            "the environment spec is not FROZEN",
        ));
    }
    if require_str(plan.get("status"), "plan.status", 2_000)? != "FROZEN" {
        return Err(builder_error(
            EnvironmentBlockerCode::EnvironmentNotFrozen,
            "the environment plan is not FROZEN",
        ));
    }
    for field in [
        "specId",
        "projectId",
        "requestId",
        "actionId",
        "baseCommit",
        "planId",
    ] {
        require_str(spec.get(field), &format!("spec.{field}"), 200)?;
    }
    require_str(plan.get("planId"), "plan.planId", 200)?;
    if !spec
        .get("specSha256")
        .and_then(Value::as_str)
        .is_some_and(is_sha256)
        || !plan
            .get("planSha256")
            .and_then(Value::as_str)
            .is_some_and(is_sha256)
    {
        return Err(builder_error(
            EnvironmentBlockerCode::EnvironmentSpecInvalid,
            "spec.specSha256 and plan.planSha256 must be SHA-256",
        ));
    }
    if spec.get("planSha256") != plan.get("planSha256") {
        return Err(builder_error(
            EnvironmentBlockerCode::EnvironmentHashMismatch,
            "the spec does not bind the supplied plan hash",
        ));
    }
    for field in ["projectId", "requestId", "actionId", "baseCommit", "planId"] {
        if spec.get(field) != plan.get(field) {
            return Err(builder_error(
                EnvironmentBlockerCode::EnvironmentHashMismatch,
                format!("spec.{field} does not match the plan"),
            ));
        }
    }
    let platform = require_str(spec.get("platform"), "spec.platform", 64)?;
    crate::runtime_config::validate_platform_token(&platform).map_err(|message| {
        builder_error(
            EnvironmentBlockerCode::EnvironmentUnsupported,
            format!("builder platform {platform} is invalid: {message}"),
        )
    })?;
    if !descriptor_platform.is_empty() && platform != descriptor_platform {
        return Err(builder_error(
            EnvironmentBlockerCode::EnvironmentHashMismatch,
            "the spec platform does not match the builder descriptor",
        ));
    }
    let nix_version = require_str(spec.get("nixVersion"), "spec.nixVersion", 64)?;
    let devenv_version = require_str(spec.get("devenvVersion"), "spec.devenvVersion", 64)?;
    if nix_version != actual_nix_version {
        return Err(builder_error(
            EnvironmentBlockerCode::EnvironmentHashMismatch,
            format!(
                "the spec pins Nix {nix_version} but the builder provides {actual_nix_version}"
            ),
        ));
    }
    if devenv_version != actual_devenv_version {
        return Err(builder_error(
            EnvironmentBlockerCode::EnvironmentHashMismatch,
            format!(
                "the spec pins devenv {devenv_version} but the builder provides {actual_devenv_version}"
            ),
        ));
    }
    let image = require_str(spec.get("builderImage"), "spec.builderImage", 512)?;
    let digest = require_str(
        spec.get("builderImageDigest"),
        "spec.builderImageDigest",
        71,
    )?;
    if image.is_empty() || !is_digest(&digest) {
        return Err(builder_error(
            EnvironmentBlockerCode::EnvironmentBuilderUnavailable,
            "the frozen spec has no digest-pinned builder image",
        ));
    }
    if !descriptor_image.is_empty() && image != descriptor_image {
        return Err(builder_error(
            EnvironmentBlockerCode::EnvironmentHashMismatch,
            "the spec builder image does not match the descriptor",
        ));
    }
    if !descriptor_digest.is_empty() && digest != descriptor_digest {
        return Err(builder_error(
            EnvironmentBlockerCode::EnvironmentHashMismatch,
            "the spec builder digest does not match the descriptor",
        ));
    }
    let builder = require_mapping(plan.get("builder").unwrap_or(&null), "plan.builder")?;
    if get_str(builder, "image") != image
        || get_str(builder, "digest") != digest
        || get_str(builder, "platform") != platform
        || get_str(builder, "policyRevision") != BUILDER_POLICY_REVISION
    {
        return Err(builder_error(
            EnvironmentBlockerCode::EnvironmentHashMismatch,
            "the plan builder descriptor does not match the spec",
        ));
    }
    validate_nixpkgs_pin(&plan)?;
    let plan_policy = validate_plan_license_policy(&plan)?;
    let spec_policy = validate_spec_license_policy(&spec)?;
    if plan_policy != spec_policy {
        return Err(builder_error(
            EnvironmentBlockerCode::EnvironmentHashMismatch,
            "the frozen spec license policy snapshot does not match the plan inventory",
        ));
    }
    let inventory = require_mapping(
        plan.get("licenseInventory").unwrap_or(&null),
        "plan.licenseInventory",
    )?;
    if spec.get("licensePolicySha256") != inventory.get("policySha256")
        || spec.get("licenseCatalogSha256") != inventory.get("catalogSha256")
    {
        return Err(builder_error(
            EnvironmentBlockerCode::EnvironmentHashMismatch,
            "the frozen spec license policy hashes do not match the plan inventory",
        ));
    }
    let nix = plan.get("nix").unwrap_or(&null);
    if require_bool(nix.get("allowUnfree"), "plan.nix.allowUnfree")? {
        return Err(builder_error(
            EnvironmentBlockerCode::EnvironmentLicenseDenied,
            "the Nix global allowUnfree switch must remain false; an unfree package requires the frozen project policy and an exact owner override",
        ));
    }
    validate_sandbox(nix.get("sandbox").unwrap_or(&null))?;
    let inputs: &[Value] = match nix.get("inputs") {
        Some(value) => require_list(value, "plan.nix.inputs")?,
        None => &[],
    };
    if inputs.len() > MAX_INPUTS {
        return Err(builder_error(
            EnvironmentBlockerCode::EnvironmentPlanInvalid,
            "plan.nix.inputs exceeds its bound",
        ));
    }
    for entry in inputs {
        let entry = require_mapping(entry, "plan.nix.inputs entry")?;
        let name = require_str(entry.get("name"), "plan.nix.inputs.name", 100)?;
        let url = require_str(entry.get("url"), "plan.nix.inputs.url", 512)?;
        if !name.chars().all(|character| {
            character.is_ascii_alphanumeric() || matches!(character, '_' | '.' | '-')
        }) {
            return Err(builder_error(
                EnvironmentBlockerCode::EnvironmentPlanInvalid,
                "a Nix input name is not a safe identifier",
            ));
        }
        validate_pinned_url(&url, "plan.nix.inputs.url", false)?;
    }
    let plan_resources = validate_resources(plan.get("resources").unwrap_or(&null))?;
    let spec_resources = validate_resources(spec.get("resourcePolicy").unwrap_or(&null))?;
    if plan_resources != spec_resources {
        return Err(builder_error(
            EnvironmentBlockerCode::EnvironmentResourceLimit,
            "plan resources do not match the frozen spec resource policy",
        ));
    }
    let plan_network = validate_network(plan.get("network").unwrap_or(&null))?;
    let spec_network = validate_network(spec.get("networkPolicy").unwrap_or(&null))?;
    if plan_network != spec_network {
        return Err(builder_error(
            EnvironmentBlockerCode::EnvironmentNetworkDenied,
            "plan network policy does not match the frozen spec network policy",
        ));
    }
    let packages: &[Value] = match plan.get("packages") {
        Some(value) => require_list(value, "plan.packages")?,
        None => &[],
    };
    if packages.len() > MAX_PACKAGES {
        return Err(builder_error(
            EnvironmentBlockerCode::EnvironmentPlanInvalid,
            "plan.packages exceeds its bound",
        ));
    }
    for package in packages {
        let package = require_mapping(package, "plan.packages entry")?;
        require_str(package.get("name"), "plan.packages.name", 200)?;
        require_str(package.get("version"), "plan.packages.version", 64)?;
        require_str(package.get("license"), "plan.packages.license", 200)?;
    }
    Ok((spec, plan))
}

fn github_revision() -> &'static Regex {
    static REVISION: OnceLock<Regex> = OnceLock::new();
    REVISION.get_or_init(|| {
        Regex::new(r"^github:[A-Za-z0-9_.-]+/[A-Za-z0-9_.-]+/([0-9a-f]{40}|[0-9a-f]{64})(?:\?.*)?$")
            .expect("static GitHub revision pattern")
    })
}

fn locked_revision() -> &'static Regex {
    static REVISION: OnceLock<Regex> = OnceLock::new();
    REVISION.get_or_init(|| {
        Regex::new(r"[?&]rev=([0-9a-f]{40}|[0-9a-f]{64})").expect("static locked revision pattern")
    })
}

pub fn validate_pinned_url(
    url: &str,
    label: &str,
    allow_follows: bool,
) -> Result<(), EnvironmentError> {
    if allow_follows && url.contains("follows") {
        return Ok(());
    }
    if github_revision().is_match(url) {
        return Ok(());
    }
    if url.starts_with("git+https://") && locked_revision().is_match(url) {
        return Ok(());
    }
    if url.starts_with("https://") && url.contains("sha256-") {
        return Ok(());
    }
    Err(builder_error(
        EnvironmentBlockerCode::EnvironmentPinMissing,
        format!(
            "{label} must be an exact GitHub revision, a git URL with rev=, or a hash-pinned archive"
        ),
    ))
}

pub fn validate_environment_files(
    plan: &Value,
    source_workspace: &Path,
) -> Result<Vec<EnvironmentFile>, EnvironmentError> {
    let null = Value::Null;
    let entries = require_list(plan.get("files").unwrap_or(&null), "plan.files")?;
    if entries.is_empty() {
        return Err(builder_error(
            EnvironmentBlockerCode::EnvironmentPlanInvalid,
            "the environment plan has no environment files",
        ));
    }
    if entries.len() > MAX_ENVIRONMENT_FILES {
        return Err(builder_error(
            EnvironmentBlockerCode::EnvironmentPlanInvalid,
            "the environment plan has too many environment files",
        ));
    }
    let mut by_path: BTreeMap<String, EnvironmentFile> = BTreeMap::new();
    for raw in entries {
        let entry = require_mapping(raw, "plan.files entry")?;
        let path_value = entry
            .get("path")
            .and_then(Value::as_str)
            .unwrap_or_default();
        let path = safe_relative_path(path_value).map_err(|error| {
            builder_error(
                EnvironmentBlockerCode::EnvironmentPlanInvalid,
                format!("environment file path: {error}"),
            )
        })?;
        if by_path.contains_key(&path) {
            return Err(builder_error(
                EnvironmentBlockerCode::EnvironmentPlanInvalid,
                format!("duplicate environment file path {path}"),
            ));
        }
        let origin = require_str(entry.get("origin"), &format!("{path}.origin"), 32)?;
        if !matches!(origin.as_str(), "PROJECT" | "GENERATED") {
            return Err(builder_error(
                EnvironmentBlockerCode::EnvironmentPlanInvalid,
                format!("environment file {path} has an unknown origin"),
            ));
        }
        let expected = require_str(entry.get("sha256"), &format!("{path}.sha256"), 64)?;
        if !is_sha256(&expected) {
            return Err(builder_error(
                EnvironmentBlockerCode::EnvironmentPinMissing,
                format!("environment file {path} has no SHA-256"),
            ));
        }
        let data = if origin.as_str() == "GENERATED" {
            let Some(content) = entry.get("content").and_then(Value::as_str) else {
                return Err(builder_error(
                    EnvironmentBlockerCode::EnvironmentPlanInvalid,
                    format!("generated environment file {path} has no content"),
                ));
            };
            content.as_bytes().to_vec()
        } else {
            let source = source_workspace.join(&path);
            if !source.is_file() {
                return Err(builder_error(
                    EnvironmentBlockerCode::EnvironmentPlanInvalid,
                    format!("project environment file {path} is missing"),
                ));
            }
            fs::read(&source).map_err(|error| {
                builder_error(
                    EnvironmentBlockerCode::EnvironmentPlanInvalid,
                    format!("project environment file {path} cannot be read: {error}"),
                )
            })?
        };
        if data.len() > MAX_ENVIRONMENT_FILE_BYTES {
            return Err(builder_error(
                EnvironmentBlockerCode::EnvironmentPlanInvalid,
                format!("environment file {path} exceeds its byte bound"),
            ));
        }
        let actual = sha256_bytes(&data);
        if actual != expected {
            return Err(builder_error(
                EnvironmentBlockerCode::EnvironmentHashMismatch,
                format!("environment file {path} does not match the frozen hash"),
            ));
        }
        let text = String::from_utf8(data).map_err(|_| {
            builder_error(
                EnvironmentBlockerCode::EnvironmentPlanInvalid,
                format!("environment file {path} is not UTF-8 text"),
            )
        })?;
        by_path.insert(
            path.clone(),
            EnvironmentFile {
                path,
                sha256: expected,
                origin,
                content: text,
            },
        );
    }
    let names: BTreeSet<&str> = by_path
        .keys()
        .filter_map(|path| Path::new(path).file_name().and_then(|name| name.to_str()))
        .collect();
    if !names.contains("flake.nix") && !names.contains("devenv.nix") {
        return Err(builder_error(
            EnvironmentBlockerCode::EnvironmentPlanInvalid,
            "the environment plan must contain a flake.nix or devenv.nix",
        ));
    }
    Ok(by_path.into_values().collect())
}

fn forbidden_nix_patterns() -> &'static Vec<(Regex, EnvironmentBlockerCode, &'static str)> {
    static PATTERNS: OnceLock<Vec<(Regex, EnvironmentBlockerCode, &'static str)>> = OnceLock::new();
    PATTERNS.get_or_init(|| {
        use EnvironmentBlockerCode::{
            EnvironmentLicenseDenied, EnvironmentNetworkDenied, EnvironmentPinMissing,
            EnvironmentSandboxDenied,
        };
        let mut patterns = Vec::new();
        let mut add = |pattern: &str, code, label| {
            patterns.push((
                Regex::new(pattern).expect("static forbidden Nix pattern"),
                code,
                label,
            ));
        };
        add(
            r"\bbuiltins\.exec\b",
            EnvironmentSandboxDenied,
            "builtins.exec",
        );
        add(
            r"\bbuiltins\.getEnv\b",
            EnvironmentSandboxDenied,
            "builtins.getEnv",
        );
        add(
            r"\bbuiltins\.currentSystem\b",
            EnvironmentPinMissing,
            "builtins.currentSystem",
        );
        add(
            r"\bbuiltins\.storePath\b",
            EnvironmentSandboxDenied,
            "builtins.storePath",
        );
        add(r"\b__noChroot\b", EnvironmentSandboxDenied, "__noChroot");
        add(r"\b--impure\b", EnvironmentSandboxDenied, "--impure");
        add(
            r"\bimpure\s*[=:]\s*true\b",
            EnvironmentSandboxDenied,
            "impure=true",
        );
        add(
            r"\bimport\s+<nixpkgs>",
            EnvironmentPinMissing,
            "import <nixpkgs>",
        );
        add(r"unfree", EnvironmentLicenseDenied, "unfree policy");
        add(
            r"\bbuiltins\.getAttr\b",
            EnvironmentSandboxDenied,
            "builtins.getAttr",
        );
        add(
            r"\bbuiltins\.listToAttrs\b",
            EnvironmentSandboxDenied,
            "builtins.listToAttrs",
        );
        add(
            r"\bbuiltins\.mapAttrs\b",
            EnvironmentSandboxDenied,
            "builtins.mapAttrs",
        );
        add(
            r"\bbuiltins\.fromJSON\b",
            EnvironmentSandboxDenied,
            "builtins.fromJSON",
        );
        add(
            r"\bbuiltins\.attrNames\b",
            EnvironmentSandboxDenied,
            "builtins.attrNames",
        );
        add(
            r"\bbuiltins\.functionArgs\b",
            EnvironmentSandboxDenied,
            "builtins.functionArgs",
        );
        add(
            r"\bsandbox\s*=\s*false\b",
            EnvironmentSandboxDenied,
            "sandbox=false",
        );
        add(
            r"\bnixConfig\s*=\b",
            EnvironmentSandboxDenied,
            "flake nixConfig",
        );
        add(
            r"\bextra-substituters\b",
            EnvironmentNetworkDenied,
            "extra substituter",
        );
        add(
            r"\bextra-trusted-public-keys\b",
            EnvironmentNetworkDenied,
            "extra trusted key",
        );
        add(
            r"\b(?:builtins\.)?fetchTarball\b",
            EnvironmentPinMissing,
            "fetchTarball",
        );
        add(
            r"\b(?:builtins\.)?fetchGit\b",
            EnvironmentPinMissing,
            "fetchGit",
        );
        add(
            r"\b(?:builtins\.)?fetchurl\b",
            EnvironmentPinMissing,
            "fetchurl",
        );
        add(
            r"\b(?:builtins\.)?fetchTree\b",
            EnvironmentPinMissing,
            "fetchTree",
        );
        patterns
    })
}

fn yaml_bool() -> &'static Regex {
    static BOOL: OnceLock<Regex> = OnceLock::new();
    BOOL.get_or_init(|| {
        Regex::new(r"^\s*([A-Za-z0-9_-]+)\s*:\s*(true|false)\s*$")
            .expect("static devenv boolean pattern")
    })
}

fn input_url() -> &'static Regex {
    static INPUT: OnceLock<Regex> = OnceLock::new();
    INPUT.get_or_init(|| {
        Regex::new(r#"\binputs(?:\.[A-Za-z0-9_.-]+)*\.url\s*=\s*["']([^"']+)["']"#)
            .expect("static flake input pattern")
    })
}

fn yaml_input_url() -> &'static Regex {
    static INPUT: OnceLock<Regex> = OnceLock::new();
    INPUT.get_or_init(|| {
        Regex::new(r#"^\s*url:\s*["']?([^"'\s]+)["']?\s*$"#).expect("static YAML input pattern")
    })
}

fn validate_fetch_use(
    file: &EnvironmentFile,
    label: &str,
    code: EnvironmentBlockerCode,
) -> Result<(), EnvironmentError> {
    let pattern = Regex::new(&format!(r"\b{}\b", regex::escape(label)))
        .map_err(|_| builder_error(code, format!("{} has an invalid fetch pattern", file.path)))?;
    let sha = Regex::new(r#"\bsha256\s*=\s*["'][A-Za-z0-9+/=_-]{20,}["']"#)
        .expect("static fetch hash pattern");
    let rev = Regex::new(r#"\brev\s*=\s*["'][0-9a-f]{40,64}["']"#)
        .expect("static fetch revision pattern");
    let nar = Regex::new(r#"\bnarHash\s*=\s*["']sha256-[A-Za-z0-9+/=_-]+["']"#)
        .expect("static fetch narHash pattern");
    for found in pattern.find_iter(&file.content) {
        let window: String = file.content[found.start()..].chars().take(2_000).collect();
        let pinned = if matches!(label, "fetchTarball" | "fetchurl") {
            sha.is_match(&window)
        } else {
            rev.is_match(&window) || nar.is_match(&window)
        };
        if !pinned {
            return Err(builder_error(
                code,
                format!("{} has an unpinned {label}", file.path),
            ));
        }
    }
    Ok(())
}

pub fn validate_nix_constructs(files: &[EnvironmentFile]) -> Result<(), EnvironmentError> {
    for file in files {
        if !(file.path.ends_with(".nix")
            || file.path.ends_with(".yaml")
            || file.path.ends_with(".yml"))
        {
            continue;
        }
        for (pattern, code, label) in forbidden_nix_patterns() {
            if !pattern.is_match(&file.content) {
                continue;
            }
            if matches!(
                *label,
                "fetchTarball" | "fetchGit" | "fetchurl" | "fetchTree"
            ) {
                validate_fetch_use(file, label, *code)?;
                continue;
            }
            if *label == "builtins.currentSystem" && file.path.ends_with("flake.nix") {
                return Err(builder_error(
                    *code,
                    format!("{} uses {label}, which is not reproducible", file.path),
                ));
            }
            return Err(builder_error(
                *code,
                format!("{} contains forbidden construct {label}", file.path),
            ));
        }
        if file.path.ends_with("devenv.yaml") || file.path.ends_with("devenv.yml") {
            for captures in yaml_bool().captures_iter(&file.content) {
                let name = captures.get(1).map(|m| m.as_str()).unwrap_or_default();
                let value = captures.get(2).map(|m| m.as_str()).unwrap_or_default();
                if name == "impure" && value == "true" {
                    return Err(builder_error(
                        EnvironmentBlockerCode::EnvironmentSandboxDenied,
                        format!("{} enables impure evaluation", file.path),
                    ));
                }
                if name == "sandbox" && value == "false" {
                    return Err(builder_error(
                        EnvironmentBlockerCode::EnvironmentSandboxDenied,
                        format!("{} disables the Nix sandbox", file.path),
                    ));
                }
                if name == "allowUnfree" && value == "true" {
                    return Err(builder_error(
                        EnvironmentBlockerCode::EnvironmentLicenseDenied,
                        format!("{} enables unfree packages", file.path),
                    ));
                }
            }
        }
        if file.path.ends_with("flake.nix") {
            for captures in input_url().captures_iter(&file.content) {
                let url = captures.get(1).map(|m| m.as_str()).unwrap_or_default();
                if url.starts_with("path:") {
                    return Err(builder_error(
                        EnvironmentBlockerCode::EnvironmentSandboxDenied,
                        "a flake input points at a host path",
                    ));
                }
                if url.starts_with("github:")
                    || url.starts_with("git+https://")
                    || url.starts_with("https://")
                {
                    validate_pinned_url(url, &format!("{} input", file.path), false)?;
                }
            }
        }
        if file.path.ends_with("devenv.yaml") || file.path.ends_with("devenv.yml") {
            for captures in yaml_input_url().captures_iter(&file.content) {
                let url = captures.get(1).map(|m| m.as_str()).unwrap_or_default();
                if url.starts_with("path:") {
                    return Err(builder_error(
                        EnvironmentBlockerCode::EnvironmentSandboxDenied,
                        "a devenv input points at a host path",
                    ));
                }
                validate_pinned_url(url, &format!("{} input", file.path), false)?;
            }
        }
    }
    Ok(())
}

pub fn validate_lock_pins(
    files: &[EnvironmentFile],
    plan: &Value,
    spec: &Value,
) -> Result<(), EnvironmentError> {
    let by_name: BTreeMap<&str, &EnvironmentFile> = files
        .iter()
        .filter_map(|file| {
            Path::new(&file.path)
                .file_name()
                .and_then(|name| name.to_str())
                .map(|name| (name, file))
        })
        .collect();
    let flake_lock = by_name.get("flake.lock").copied();
    let devenv_lock = by_name.get("devenv.lock").copied();
    if flake_lock.is_none() && devenv_lock.is_none() {
        return Err(builder_error(
            EnvironmentBlockerCode::EnvironmentPinMissing,
            "the environment has no flake.lock or devenv.lock",
        ));
    }
    let expected_flake = spec
        .get("flakeLockSha256")
        .and_then(Value::as_str)
        .unwrap_or_default();
    let expected_devenv = spec
        .get("devenvLockSha256")
        .and_then(Value::as_str)
        .unwrap_or_default();
    if let Some(file) = flake_lock {
        if !is_sha256(expected_flake) || expected_flake != file.sha256.as_str() {
            return Err(builder_error(
                EnvironmentBlockerCode::EnvironmentHashMismatch,
                "flake.lock does not match the frozen spec",
            ));
        }
        validate_lock_document(file, plan, "flake.lock")?;
    } else if !expected_flake.is_empty() {
        return Err(builder_error(
            EnvironmentBlockerCode::EnvironmentHashMismatch,
            "the spec requires a flake.lock that is not present",
        ));
    }
    if let Some(file) = devenv_lock {
        if !is_sha256(expected_devenv) || expected_devenv != file.sha256.as_str() {
            return Err(builder_error(
                EnvironmentBlockerCode::EnvironmentHashMismatch,
                "devenv.lock does not match the frozen spec",
            ));
        }
        validate_lock_document(file, plan, "devenv.lock")?;
    } else if !expected_devenv.is_empty() {
        return Err(builder_error(
            EnvironmentBlockerCode::EnvironmentHashMismatch,
            "the spec requires a devenv.lock that is not present",
        ));
    }
    Ok(())
}

fn validate_lock_document(
    file: &EnvironmentFile,
    plan: &Value,
    label: &str,
) -> Result<(), EnvironmentError> {
    let document: Value = serde_json::from_str(&file.content).map_err(|_| {
        builder_error(
            EnvironmentBlockerCode::EnvironmentPinMissing,
            format!("{label} is not valid JSON"),
        )
    })?;
    let nodes = document
        .get("nodes")
        .and_then(Value::as_object)
        .filter(|nodes| !nodes.is_empty())
        .ok_or_else(|| {
            builder_error(
                EnvironmentBlockerCode::EnvironmentPinMissing,
                format!("{label} has no nodes"),
            )
        })?;
    if nodes.len() > MAX_INPUTS + 4 {
        return Err(builder_error(
            EnvironmentBlockerCode::EnvironmentPlanInvalid,
            format!("{label} exceeds its input bound"),
        ));
    }
    let plan_inputs: BTreeSet<String> = plan
        .get("nix")
        .and_then(|nix| nix.get("inputs"))
        .and_then(Value::as_array)
        .map(|inputs| {
            inputs
                .iter()
                .filter_map(|entry| entry.get("name").and_then(Value::as_str))
                .map(str::to_owned)
                .collect()
        })
        .unwrap_or_default();
    let nixpkgs = plan
        .get("nix")
        .and_then(|nix| nix.get("nixpkgs"))
        .and_then(Value::as_str)
        .unwrap_or_default();
    let nixpkgs_rev = nixpkgs
        .strip_prefix(NIXPKGS_PREFIX)
        .and_then(|rest| rest.split('?').next())
        .unwrap_or_default();
    let mut root_inputs = BTreeSet::new();
    for (name, node) in nodes {
        let Some(node) = node.as_object() else {
            return Err(builder_error(
                EnvironmentBlockerCode::EnvironmentPinMissing,
                format!("{label} node {name} is invalid"),
            ));
        };
        if name.as_str() == "root" {
            if let Some(inputs) = node.get("inputs").and_then(Value::as_object) {
                root_inputs = inputs.keys().cloned().collect();
            }
            continue;
        }
        let locked = node
            .get("locked")
            .and_then(Value::as_object)
            .ok_or_else(|| {
                builder_error(
                    EnvironmentBlockerCode::EnvironmentPinMissing,
                    format!("{label} node {name} has no locked data"),
                )
            })?;
        if let Some(nar_hash) = locked.get("narHash")
            && !nar_hash
                .as_str()
                .is_some_and(|value| value.starts_with("sha256-"))
        {
            return Err(builder_error(
                EnvironmentBlockerCode::EnvironmentPinMissing,
                format!("{label} node {name} has an invalid narHash"),
            ));
        }
        let kind = locked
            .get("type")
            .and_then(Value::as_str)
            .unwrap_or_default();
        match kind {
            "github" => {
                let rev = locked
                    .get("rev")
                    .and_then(Value::as_str)
                    .unwrap_or_default();
                if !is_git_revision(rev) {
                    return Err(builder_error(
                        EnvironmentBlockerCode::EnvironmentPinMissing,
                        format!("{label} node {name} has no exact revision"),
                    ));
                }
                if locked.get("repo").and_then(Value::as_str) == Some("nixpkgs")
                    && rev != nixpkgs_rev
                {
                    return Err(builder_error(
                        EnvironmentBlockerCode::EnvironmentHashMismatch,
                        format!("{label} nixpkgs does not match the plan"),
                    ));
                }
            }
            "git" => {
                let rev = locked
                    .get("rev")
                    .and_then(Value::as_str)
                    .unwrap_or_default();
                if !is_git_revision(rev) {
                    return Err(builder_error(
                        EnvironmentBlockerCode::EnvironmentPinMissing,
                        format!("{label} node {name} has no exact revision"),
                    ));
                }
            }
            "tarball" => {
                let url = locked
                    .get("url")
                    .and_then(Value::as_str)
                    .unwrap_or_default();
                let nar = locked
                    .get("narHash")
                    .and_then(Value::as_str)
                    .unwrap_or_default();
                if !url.starts_with("https://") || !nar.starts_with("sha256-") {
                    return Err(builder_error(
                        EnvironmentBlockerCode::EnvironmentPinMissing,
                        format!("{label} node {name} has no pinned tarball"),
                    ));
                }
            }
            other => {
                return Err(builder_error(
                    EnvironmentBlockerCode::EnvironmentUnsupported,
                    format!("{label} uses an unsupported input type {other:?}"),
                ));
            }
        }
    }
    let allowed: BTreeSet<String> = root_inputs
        .into_iter()
        .chain(["nixpkgs".to_owned(), "devenv".to_owned()])
        .collect();
    if !plan_inputs.is_empty() && !plan_inputs.is_subset(&allowed) {
        return Err(builder_error(
            EnvironmentBlockerCode::EnvironmentPinMissing,
            format!("{label} contains an input outside the plan policy"),
        ));
    }
    Ok(())
}

fn parse_license_entries(entries: &[Value]) -> Result<Vec<LicenseEntry>, EnvironmentError> {
    entries
        .iter()
        .map(|entry| {
            let entry = require_mapping(entry, "license inventory entry")?;
            Ok(LicenseEntry {
                name: get_str(entry, "name"),
                version: get_str(entry, "version"),
                license: get_str(entry, "license"),
                source: get_str(entry, "source"),
                sha256: get_str(entry, "sha256"),
                unfree: entry
                    .get("unfree")
                    .and_then(Value::as_bool)
                    .unwrap_or(false),
                owner_override_id: entry
                    .get("ownerOverrideId")
                    .and_then(Value::as_str)
                    .map(str::to_owned),
                attribution: get_str(entry, "attribution"),
            })
        })
        .collect()
}

pub fn core_entries_sha256(entries: &[Value]) -> Result<String, EnvironmentError> {
    let entries = parse_license_entries(entries)?;
    Ok(license_entries_sha256(&entries))
}

pub fn validate_sbom_binding(spec: &Value, plan: &Value) -> Result<String, EnvironmentError> {
    let null = Value::Null;
    let expected = spec
        .get("sbomSha256")
        .and_then(Value::as_str)
        .unwrap_or_default();
    if !is_sha256(expected) {
        return Err(builder_error(
            EnvironmentBlockerCode::EnvironmentHashMismatch,
            "the frozen spec has no valid SBOM hash",
        ));
    }
    let inventory = require_mapping(
        plan.get("licenseInventory").unwrap_or(&null),
        "plan.licenseInventory",
    )?;
    let entries = require_list(
        inventory.get("entries").unwrap_or(&null),
        "plan.licenseInventory.entries",
    )?;
    let computed = core_entries_sha256(entries)?;
    if expected != computed {
        return Err(builder_error(
            EnvironmentBlockerCode::EnvironmentHashMismatch,
            "the generated SBOM does not match the frozen spec SBOM hash",
        ));
    }
    if inventory.get("sbomSha256").and_then(Value::as_str) != Some(expected) {
        return Err(builder_error(
            EnvironmentBlockerCode::EnvironmentHashMismatch,
            "the license inventory SBOM hash is inconsistent",
        ));
    }
    let expected_inventory = spec
        .get("licenseInventorySha256")
        .and_then(Value::as_str)
        .unwrap_or_default();
    if !is_sha256(expected_inventory)
        || inventory.get("inventorySha256").and_then(Value::as_str) != Some(expected_inventory)
    {
        return Err(builder_error(
            EnvironmentBlockerCode::EnvironmentHashMismatch,
            "the frozen license inventory hash is inconsistent",
        ));
    }
    Ok(computed)
}

/// Parse and validate the frozen project policy carried by a plan inventory.
pub fn validate_plan_license_policy(
    plan: &Value,
) -> Result<LicensePolicySnapshot, EnvironmentError> {
    let null = Value::Null;
    let inventory = require_mapping(
        plan.get("licenseInventory").unwrap_or(&null),
        "plan.licenseInventory",
    )?;
    let raw_policy = inventory.get("licensePolicy").ok_or_else(|| {
        builder_error(
            EnvironmentBlockerCode::EnvironmentPlanInvalid,
            "the plan license inventory has no frozen licensePolicy",
        )
    })?;
    let policy = parse_policy_snapshot(raw_policy, "plan.licenseInventory.licensePolicy")?;
    if require_str(
        inventory.get("policyRevision"),
        "plan.licenseInventory.policyRevision",
        128,
    )? != LICENSE_POLICY_REVISION
    {
        return Err(builder_error(
            EnvironmentBlockerCode::EnvironmentLicenseUnknown,
            "the license inventory uses an unknown policy revision",
        ));
    }
    let catalog_sha = require_str(
        inventory.get("catalogSha256"),
        "plan.licenseInventory.catalogSha256",
        64,
    )?;
    if !is_sha256(&catalog_sha) || catalog_sha != default_catalog_sha256() {
        return Err(builder_error(
            EnvironmentBlockerCode::EnvironmentHashMismatch,
            "the license inventory catalogue hash is inconsistent",
        ));
    }
    let policy_sha = require_str(
        inventory.get("policySha256"),
        "plan.licenseInventory.policySha256",
        64,
    )?;
    if !is_sha256(&policy_sha) || policy_sha != policy_sha256(&policy) {
        return Err(builder_error(
            EnvironmentBlockerCode::EnvironmentHashMismatch,
            "the license inventory policy digest does not match its frozen policy",
        ));
    }
    Ok(policy)
}

/// Parse and validate the frozen project policy carried by an environment spec.
pub fn validate_spec_license_policy(
    spec: &Value,
) -> Result<LicensePolicySnapshot, EnvironmentError> {
    let raw_policy = spec.get("licensePolicy").ok_or_else(|| {
        builder_error(
            EnvironmentBlockerCode::EnvironmentSpecInvalid,
            "the frozen spec has no licensePolicy snapshot",
        )
    })?;
    let policy = parse_policy_snapshot(raw_policy, "spec.licensePolicy")?;
    let policy_sha = require_str(
        spec.get("licensePolicySha256"),
        "spec.licensePolicySha256",
        64,
    )?;
    if !is_sha256(&policy_sha) || policy_sha != policy_sha256(&policy) {
        return Err(builder_error(
            EnvironmentBlockerCode::EnvironmentHashMismatch,
            "the frozen spec license policy digest does not match its policy",
        ));
    }
    let catalog_sha = require_str(
        spec.get("licenseCatalogSha256"),
        "spec.licenseCatalogSha256",
        64,
    )?;
    if !is_sha256(&catalog_sha) || catalog_sha != default_catalog_sha256() {
        return Err(builder_error(
            EnvironmentBlockerCode::EnvironmentHashMismatch,
            "the frozen spec license catalogue hash is inconsistent",
        ));
    }
    Ok(policy)
}

fn parse_policy_snapshot(
    value: &Value,
    label: &str,
) -> Result<LicensePolicySnapshot, EnvironmentError> {
    let snapshot: LicensePolicySnapshot =
        serde_json::from_value(value.clone()).map_err(|error| {
            builder_error(
                EnvironmentBlockerCode::EnvironmentPlanInvalid,
                format!("{label} is missing or invalid: {error}"),
            )
        })?;
    snapshot.normalized().map_err(|error| {
        builder_error(
            EnvironmentBlockerCode::EnvironmentPlanInvalid,
            format!("{label} is invalid: {error}"),
        )
    })
}

pub fn validate_license_expression(
    value: &str,
    policy: &LicensePolicySnapshot,
) -> Result<(), EnvironmentError> {
    let value = value.trim();
    if value.is_empty() || matches!(value, "NONE" | "NOASSERTION" | "UNLICENSED" | "UNKNOWN") {
        return Err(builder_error(
            EnvironmentBlockerCode::EnvironmentLicenseUnknown,
            format!("the license expression {value:?} is unknown"),
        ));
    }
    match evaluate(value, LicenseContext::Selected, default_catalog(), policy) {
        LicenseDecision::Allowed => Ok(()),
        LicenseDecision::Denied => Err(builder_error(
            EnvironmentBlockerCode::EnvironmentLicenseDenied,
            format!("the license expression {value} is denied by the frozen project policy"),
        )),
        LicenseDecision::Unknown | LicenseDecision::NotEvaluated => Err(builder_error(
            EnvironmentBlockerCode::EnvironmentLicenseUnknown,
            format!("the license expression {value} is unknown"),
        )),
    }
}

const SOURCE_LICENSE_ORIGINS_JSON: &str =
    include_str!("../../../deploy/environment-builder/policy/source_license_origins.json");

const REQUIRED_SOURCE_LICENSE_EVIDENCE: [&str; 4] = [
    "compositionAuditCanonicalVerifyLogSha256",
    "compositionAuditSha256Sums",
    "independentReconstructionSha256Sums",
    "licenseEvidenceV2Sha256",
];

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct ReviewedSourceLicenseOrigins {
    schema_version: u32,
    evidence: BTreeMap<String, String>,
    identities: Vec<ReviewedSourceLicenseEntry>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct ReviewedSourceLicenseEntry {
    name: String,
    version: String,
    version_state: LicenseVersionState,
    license: String,
    unfree: bool,
    source_origin: SourceLicenseOrigin,
}

type ReviewedOriginKey = (String, String, String);

fn parse_reviewed_source_license_origins()
-> Result<BTreeMap<ReviewedOriginKey, ReviewedSourceLicenseEntry>, String> {
    let document: ReviewedSourceLicenseOrigins = serde_json::from_str(SOURCE_LICENSE_ORIGINS_JSON)
        .map_err(|_| "the reviewed source license origins are not valid JSON".to_owned())?;
    if document.schema_version != 1 {
        return Err("unsupported reviewed source license origins schema".to_owned());
    }
    if document.evidence.len() != REQUIRED_SOURCE_LICENSE_EVIDENCE.len()
        || !REQUIRED_SOURCE_LICENSE_EVIDENCE.iter().all(|key| {
            document
                .evidence
                .get(*key)
                .is_some_and(|value| is_sha256(value))
        })
    {
        return Err("the reviewed source license evidence binding is malformed".to_owned());
    }
    let mut origins = BTreeMap::new();
    for entry in document.identities {
        let key = (
            entry.source_origin.pin.clone(),
            entry.source_origin.deriver.clone(),
            entry.source_origin.store_path.clone(),
        );
        if origins.insert(key, entry).is_some() {
            return Err("a reviewed source license origin is duplicated".to_owned());
        }
    }
    if origins.is_empty() {
        return Err("the reviewed source license origins are empty".to_owned());
    }
    Ok(origins)
}

fn reviewed_source_license_origins()
-> Result<&'static BTreeMap<ReviewedOriginKey, ReviewedSourceLicenseEntry>, EnvironmentError> {
    static ORIGINS: OnceLock<
        Result<BTreeMap<ReviewedOriginKey, ReviewedSourceLicenseEntry>, String>,
    > = OnceLock::new();
    ORIGINS
        .get_or_init(parse_reviewed_source_license_origins)
        .as_ref()
        .map_err(|message| {
            builder_error(
                EnvironmentBlockerCode::EnvironmentLicenseUnknown,
                message.clone(),
            )
        })
}

fn is_nar_hash(value: &str) -> bool {
    if is_sha256(value) {
        return true;
    }
    let Some(rest) = value.strip_prefix("sha256-") else {
        return false;
    };
    base64::engine::general_purpose::STANDARD
        .decode(rest)
        .is_ok_and(|decoded| decoded.len() == 32)
}

fn validate_source_license_origin(
    value: &Value,
    path: &str,
    name: &str,
    license_value: &str,
) -> Result<SourceLicenseOrigin, EnvironmentError> {
    let origin: SourceLicenseOrigin = serde_json::from_value(value.clone()).map_err(|_| {
        builder_error(
            EnvironmentBlockerCode::EnvironmentLicenseUnknown,
            "a source license origin has unexpected or missing fields",
        )
    })?;
    let mut seen = BTreeSet::new();
    if name
        .chars()
        .any(|character| matches!(character, '*' | '?' | '[' | ']'))
        || !origin.pin.starts_with(NIXPKGS_PREFIX)
        || origin.store_path != path
        || !origin.deriver.starts_with("/nix/store/")
        || !origin.deriver.ends_with(".drv")
        || !is_nar_hash(&origin.nar_hash)
        || !origin.source_store_path.starts_with("/nix/store/")
        || !is_nar_hash(&origin.source_nar_sha256)
        || origin.license_file != "COPYING"
        || origin.license_file_sha256
            != "b1269cab8c739a49b41c7f89a679805b200f268246fe9ee077c91da78b602f9e"
        || origin.license != "MIT"
        || license_value != "MIT"
        || !is_nar_hash(&origin.composition_nar_sha256)
        || origin.composition_nar_sha256 != origin.nar_hash
        || origin.composition_nar_size == 0
        || origin.composition_nar_size > 256 * 1024 * 1024
        || origin.input_sources.is_empty()
        || origin.input_sources.len() > MAX_CLOSURE_PACKAGES
    {
        return Err(builder_error(
            EnvironmentBlockerCode::EnvironmentLicenseUnknown,
            format!("the source license origin for {name} is inconsistent"),
        ));
    }
    for input in &origin.input_sources {
        if !input.store_path.starts_with("/nix/store/")
            || !is_sha256(&input.sha256)
            || !is_sha256(&input.source_sha256)
            || input.sha256 != input.source_sha256
            || input.source_path.is_empty()
            || input.source_path.starts_with('/')
            || input.source_path.split('/').any(|part| part == "..")
            || !seen.insert(input.store_path.as_str())
        {
            return Err(builder_error(
                EnvironmentBlockerCode::EnvironmentLicenseUnknown,
                "a source license input pair is inconsistent",
            ));
        }
    }
    let key = (
        origin.pin.clone(),
        origin.deriver.clone(),
        origin.store_path.clone(),
    );
    let Some(reviewed) = reviewed_source_license_origins()?.get(&key) else {
        return Err(builder_error(
            EnvironmentBlockerCode::EnvironmentLicenseUnknown,
            format!("the source license origin for {name} is not a reviewed exact origin"),
        ));
    };
    if reviewed.name.as_str() != name
        || !reviewed.version.is_empty()
        || reviewed.version_state != LicenseVersionState::Unversioned
        || reviewed.license != origin.license
        || reviewed.unfree
        || reviewed.source_origin != origin
    {
        return Err(builder_error(
            EnvironmentBlockerCode::EnvironmentLicenseUnknown,
            format!("the source license origin for {name} is not a reviewed exact origin"),
        ));
    }
    Ok(origin)
}

pub fn validate_closure_licenses(
    entries: &Value,
    policy: &LicensePolicySnapshot,
) -> Result<Vec<ClosureLicense>, EnvironmentError> {
    let entries = require_list(entries, "closure license entries")?;
    if entries.len() > MAX_CLOSURE_PACKAGES {
        return Err(builder_error(
            EnvironmentBlockerCode::EnvironmentLicenseUnknown,
            "the environment closure exceeds its package bound",
        ));
    }
    let mut observed = Vec::with_capacity(entries.len());
    for entry in entries {
        let entry = require_mapping(entry, "closure license entry")?;
        let path = require_str(entry.get("path"), "closure license path", 512)?;
        if !path.starts_with("/nix/store/") {
            return Err(builder_error(
                EnvironmentBlockerCode::EnvironmentLicenseUnknown,
                "a closure license path is not a Nix store path",
            ));
        }
        let name = require_str(entry.get("name"), "closure license name", 200)?;
        let version_state = match entry.get("versionState").and_then(Value::as_str) {
            None | Some("known") => LicenseVersionState::Known,
            Some("unversioned") => LicenseVersionState::Unversioned,
            Some(_) => {
                return Err(builder_error(
                    EnvironmentBlockerCode::EnvironmentLicenseUnknown,
                    "a closure identity version state must be known or unversioned",
                ));
            }
        };
        let license_value = require_str(entry.get("license"), "closure license expression", 200)?;
        let (version, source_origin) = if version_state == LicenseVersionState::Unversioned {
            let Some(origin_value) = entry.get("sourceOrigin") else {
                return Err(builder_error(
                    EnvironmentBlockerCode::EnvironmentLicenseUnknown,
                    "an unversioned closure identity requires an exact source license origin",
                ));
            };
            let version_present = entry
                .get("version")
                .is_some_and(|value| !value.is_null() && value.as_str() != Some(""));
            if version_present {
                return Err(builder_error(
                    EnvironmentBlockerCode::EnvironmentLicenseUnknown,
                    "an unversioned closure identity must not carry a version",
                ));
            }
            let origin =
                validate_source_license_origin(origin_value, &path, &name, &license_value)?;
            (String::new(), Some(origin))
        } else {
            let version = require_str(entry.get("version"), "closure license version", 128)?;
            if entry.get("sourceOrigin").is_some() {
                return Err(builder_error(
                    EnvironmentBlockerCode::EnvironmentLicenseUnknown,
                    "a versioned closure identity must not carry a source license origin",
                ));
            }
            (version, None)
        };
        let unfree = require_bool(entry.get("unfree"), "closure license unfree")?;
        if unfree && !policy.allow_unfree {
            return Err(builder_error(
                EnvironmentBlockerCode::EnvironmentUnfreeRequiresOwner,
                format!(
                    "transitive closure package {name} {version} is unfree and the frozen project policy does not allow unfree packages"
                ),
            ));
        }
        match evaluate(
            &license_value,
            LicenseContext::Closure,
            default_catalog(),
            policy,
        ) {
            LicenseDecision::Allowed => {}
            LicenseDecision::Denied => {
                return Err(builder_error(
                    EnvironmentBlockerCode::EnvironmentLicenseDenied,
                    format!(
                        "transitive closure package {name} {version} uses denied license {license_value}"
                    ),
                ));
            }
            LicenseDecision::Unknown | LicenseDecision::NotEvaluated => {
                return Err(builder_error(
                    EnvironmentBlockerCode::EnvironmentLicenseUnknown,
                    format!(
                        "transitive closure package {name} {version} has unknown license {license_value}"
                    ),
                ));
            }
        }
        observed.push(ClosureLicense {
            path,
            name,
            version,
            version_state,
            license: license_value,
            unfree,
            source_origin,
        });
    }
    Ok(observed)
}

/// Validate the bounded tool PATH overlay carried by a revision-aware check.
pub fn validate_tool_store_paths(paths: &[String]) -> Result<(), EnvironmentError> {
    if paths.len() > 128 {
        return Err(builder_error(
            EnvironmentBlockerCode::EnvironmentPlanInvalid,
            "tool PATH overlay exceeds its bound",
        ));
    }
    let mut previous: Option<&str> = None;
    for path in paths {
        if !path.starts_with("/nix/store/")
            || !path.ends_with("/bin")
            || path.len() > 512
            || path.chars().any(|c| c.is_whitespace() || c.is_control())
            || path.contains("..")
        {
            return Err(builder_error(
                EnvironmentBlockerCode::EnvironmentSandboxDenied,
                "tool PATH overlay contains an invalid store path",
            ));
        }
        if previous.is_some_and(|value| value >= path.as_str()) {
            return Err(builder_error(
                EnvironmentBlockerCode::EnvironmentPlanInvalid,
                "tool PATH overlay must be sorted and unique",
            ));
        }
        previous = Some(path);
    }
    Ok(())
}

pub fn validate_package_source(package: &Value) -> Result<(), EnvironmentError> {
    let package = require_mapping(package, "package")?;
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
    let valid_attr = !attr.is_empty()
        && attr.len() <= 128
        && attr.split('.').all(|part| {
            !part.is_empty()
                && part.chars().all(|character| {
                    character.is_ascii_alphanumeric() || matches!(character, '_' | '-')
                })
        });
    if name.is_empty() || !valid_attr {
        return Err(builder_error(
            EnvironmentBlockerCode::EnvironmentPlanInvalid,
            "a package nix attribute is not a bounded dotted identifier",
        ));
    }
    let source = package
        .get("source")
        .and_then(Value::as_str)
        .unwrap_or_default();
    let expected_source = format!("nixpkgs:{attr}");
    if source != "nixpkgs" && source != expected_source.as_str() {
        return Err(builder_error(
            EnvironmentBlockerCode::EnvironmentPinMissing,
            format!("package {name} source must be exactly nixpkgs or nixpkgs:{attr}"),
        ));
    }
    Ok(())
}

pub fn validate_license_inventory(spec: &Value, plan: &Value) -> Result<Value, EnvironmentError> {
    let null = Value::Null;
    let inventory = require_mapping(
        plan.get("licenseInventory").unwrap_or(&null),
        "plan.licenseInventory",
    )?;
    let policy = validate_plan_license_policy(plan)?;
    let spec_policy = validate_spec_license_policy(spec)?;
    if policy != spec_policy {
        return Err(builder_error(
            EnvironmentBlockerCode::EnvironmentHashMismatch,
            "the frozen spec license policy snapshot does not match the plan inventory",
        ));
    }
    let blockers: &[Value] = match inventory.get("blockers") {
        Some(value) => require_list(value, "plan.licenseInventory.blockers")?,
        None => &[],
    };
    if let Some(first) = blockers.first() {
        let map = first.as_object();
        let requested = map
            .and_then(|map| map.get("code"))
            .and_then(Value::as_str)
            .unwrap_or_default();
        let code = EnvironmentBlockerCode::from_code(requested).filter(|code| {
            matches!(
                *code,
                EnvironmentBlockerCode::EnvironmentLicenseBlocked
                    | EnvironmentBlockerCode::EnvironmentLicenseDenied
                    | EnvironmentBlockerCode::EnvironmentLicenseUnknown
                    | EnvironmentBlockerCode::EnvironmentUnfreeRequiresOwner
            )
        });
        let code = code.unwrap_or(EnvironmentBlockerCode::EnvironmentLicenseBlocked);
        let message = map
            .and_then(|map| map.get("message"))
            .and_then(Value::as_str)
            .unwrap_or("the license gate blocked the plan");
        return Err(builder_error(code, message));
    }
    let entries = require_list(
        inventory.get("entries").unwrap_or(&null),
        "plan.licenseInventory.entries",
    )?;
    let mut by_package: BTreeMap<(String, String), String> = BTreeMap::new();
    for entry in entries {
        let entry = require_mapping(entry, "license entry")?;
        let name = require_str(entry.get("name"), "license entry name", 200)?;
        let version = require_str(entry.get("version"), "license entry version", 64)?;
        let license = require_str(entry.get("license"), "license entry license", 200)?;
        let parsed = parse_license_entries(std::slice::from_ref(entry))?;
        if !is_substrate_license_entry(&parsed[0]) {
            validate_license_expression(&license, &policy)?;
        }
        if require_bool(entry.get("unfree"), "license entry unfree")? {
            if !policy.allow_unfree {
                return Err(builder_error(
                    EnvironmentBlockerCode::EnvironmentLicenseDenied,
                    format!(
                        "{name} {version} is unfree and the frozen project policy does not allow unfree packages"
                    ),
                ));
            }
            if entry
                .get("ownerOverrideId")
                .and_then(Value::as_str)
                .is_none_or(str::is_empty)
            {
                return Err(builder_error(
                    EnvironmentBlockerCode::EnvironmentUnfreeRequiresOwner,
                    format!(
                        "{name} {version} is unfree and the inventory has no owner override id"
                    ),
                ));
            }
        }
        by_package.insert((name.to_lowercase(), version), license);
    }
    let overrides: &[Value] = match inventory.get("overrides") {
        Some(value) => require_list(value, "plan.licenseInventory.overrides")?,
        None => &[],
    };
    let packages: &[Value] = match plan.get("packages") {
        Some(value) => require_list(value, "plan.packages")?,
        None => &[],
    };
    for package in packages {
        let package = require_mapping(package, "package entry")?;
        let name = get_str(package, "name");
        let version = get_str(package, "version");
        let license = get_str(package, "license");
        validate_package_source(package)?;
        validate_license_expression(&license, &policy)?;
        if require_bool(package.get("unfree"), "package unfree")? {
            if !policy.allow_unfree {
                return Err(builder_error(
                    EnvironmentBlockerCode::EnvironmentLicenseDenied,
                    format!(
                        "{name} {version} is unfree and the frozen project policy does not allow unfree packages"
                    ),
                ));
            }
            let matching = overrides.iter().any(|override_value| {
                let Some(override_value) = override_value.as_object() else {
                    return false;
                };
                override_value
                    .get("package")
                    .and_then(Value::as_str)
                    .is_some_and(|value| value.eq_ignore_ascii_case(name.as_str()))
                    && override_value.get("version").and_then(Value::as_str)
                        == Some(version.as_str())
                    && override_value.get("license").and_then(Value::as_str)
                        == Some(license.as_str())
                    && override_value
                        .get("reason")
                        .and_then(Value::as_str)
                        .is_some_and(|value| value.trim().chars().count() >= 8)
                    && override_value
                        .get("decisionId")
                        .and_then(Value::as_str)
                        .is_some_and(|value| !value.trim().is_empty())
            });
            if !matching {
                return Err(builder_error(
                    EnvironmentBlockerCode::EnvironmentUnfreeRequiresOwner,
                    format!("{name} {version} is unfree and has no exact owner override"),
                ));
            }
        }
        let key = (name.to_lowercase(), version.clone());
        let Some(inventory_license) = by_package.get(&key) else {
            return Err(builder_error(
                EnvironmentBlockerCode::EnvironmentLicenseUnknown,
                format!("{name} {version} has no license inventory entry"),
            ));
        };
        if inventory_license != &license {
            return Err(builder_error(
                EnvironmentBlockerCode::EnvironmentLicenseUnknown,
                format!("{name} {version} has a contradictory license expression"),
            ));
        }
    }
    let inventory_sha = inventory
        .get("inventorySha256")
        .and_then(Value::as_str)
        .unwrap_or_default();
    let sbom_sha = inventory
        .get("sbomSha256")
        .and_then(Value::as_str)
        .unwrap_or_default();
    if !is_sha256(inventory_sha) || !is_sha256(sbom_sha) {
        return Err(builder_error(
            EnvironmentBlockerCode::EnvironmentLicenseUnknown,
            "the license inventory has no content hashes",
        ));
    }
    if spec.get("licenseInventorySha256").and_then(Value::as_str) != Some(inventory_sha) {
        return Err(builder_error(
            EnvironmentBlockerCode::EnvironmentHashMismatch,
            "the spec does not bind the license inventory hash",
        ));
    }
    if spec.get("sbomSha256").and_then(Value::as_str) != Some(sbom_sha) {
        return Err(builder_error(
            EnvironmentBlockerCode::EnvironmentHashMismatch,
            "the spec does not bind the SBOM hash",
        ));
    }
    if let Some(plan_sha) = plan.get("licenseInventorySha256").and_then(Value::as_str)
        && !plan_sha.is_empty()
        && plan_sha != inventory_sha
    {
        return Err(builder_error(
            EnvironmentBlockerCode::EnvironmentHashMismatch,
            "the plan license inventory hash is inconsistent",
        ));
    }
    Ok(inventory.clone())
}

const ALLOWED_SECRET_ENVIRONMENT: &[&str] = &[
    "PATH",
    "HOME",
    "TMPDIR",
    "TMP",
    "PWD",
    "OLDPWD",
    "SHLVL",
    "_",
    "LANG",
    "LC_ALL",
    "TERM",
    "HOSTNAME",
    "NIX_CONFIG",
    "NIX_PATH",
    "NIX_REMOTE",
    "NIX_USER_CONF_FILES",
    "XDG_CACHE_HOME",
    "XDG_CONFIG_HOME",
    "XDG_DATA_HOME",
    "XDG_STATE_HOME",
    "DEVENV_ROOT",
    "DEVENV_STATE",
    "DEVENV_DOTFILE",
    "DEVENV_OFFLINE",
    "SSL_CERT_FILE",
    "SSL_CERT_DIR",
    "CURL_CA_BUNDLE",
    "HTTP_PROXY",
    "HTTPS_PROXY",
    "ALL_PROXY",
    "NO_PROXY",
    "http_proxy",
    "https_proxy",
    "all_proxy",
    "no_proxy",
    "npm_config_cache",
    "npm_config_offline",
    "npm_config_proxy",
    "npm_config_https_proxy",
    "PLAYWRIGHT_BROWSERS_PATH",
    "PLAYWRIGHT_SKIP_BROWSER_DOWNLOAD",
    "CHROMIUM_EXE",
    "FACTORY_PLAYWRIGHT_CORE",
    "FACTORY_ENVIRONMENT_BUILDER_IMAGE",
    "FACTORY_ENVIRONMENT_BUILDER_DIGEST",
    "FACTORY_ENVIRONMENT_BUILDER_PLATFORM",
    "FACTORY_ENVIRONMENT_BUILDER_POLICY_REVISION",
    "FACTORY_ENVIRONMENT_NIX_VERSION",
    "FACTORY_ENVIRONMENT_DEVENV_VERSION",
    "FACTORY_ENVIRONMENT_BUILDER_REQUEST_ID",
];

pub fn validate_secrets(
    files: &[EnvironmentFile],
    environ: &[(String, String)],
) -> Result<(), EnvironmentError> {
    for file in files {
        for pattern in secret_patterns() {
            if pattern.is_match(&file.content) {
                return Err(builder_error(
                    EnvironmentBlockerCode::EnvironmentSecretDetected,
                    format!(
                        "environment file {} contains a secret-shaped value",
                        file.path
                    ),
                ));
            }
        }
    }
    for (name, value) in environ {
        let upper = name.to_ascii_uppercase();
        if ["TOKEN", "SECRET", "PASSWORD", "CREDENTIAL", "PRIVATE_KEY"]
            .iter()
            .any(|token| upper.contains(*token))
            && !ALLOWED_SECRET_ENVIRONMENT.contains(&name.as_str())
        {
            return Err(builder_error(
                EnvironmentBlockerCode::EnvironmentSecretDetected,
                format!("the builder environment contains {name}"),
            ));
        }
        if ALLOWED_SECRET_ENVIRONMENT.contains(&name.as_str()) {
            continue;
        }
        for pattern in secret_patterns() {
            if pattern.is_match(value) {
                return Err(builder_error(
                    EnvironmentBlockerCode::EnvironmentSecretDetected,
                    format!("the builder environment value {name} is secret-shaped"),
                ));
            }
        }
    }
    Ok(())
}

pub fn validate_workspace_environment_overrides(root: &Path) -> Result<(), EnvironmentError> {
    const FORBIDDEN: &[&str] = &[
        "devenv.local.nix",
        "devenv.local.yaml",
        "devenv.local.yml",
        "flake.local.nix",
        ".envrc",
    ];
    for name in FORBIDDEN {
        let path = root.join(name);
        if path.exists() || path.symlink_metadata().is_ok() {
            return Err(builder_error(
                EnvironmentBlockerCode::EnvironmentSandboxDenied,
                format!("the project workspace contains a forbidden environment override {name}"),
            ));
        }
    }
    Ok(())
}

pub fn validate_workspace_paths(root: &Path) -> Result<(), EnvironmentError> {
    if !root.is_dir() {
        return Err(builder_error(
            EnvironmentBlockerCode::EnvironmentPlanInvalid,
            "the project workspace is missing",
        ));
    }
    let canonical = fs::canonicalize(root).map_err(|error| {
        builder_error(
            EnvironmentBlockerCode::EnvironmentPlanInvalid,
            format!("the project workspace cannot be resolved: {error}"),
        )
    })?;
    walk_workspace(root, root, &canonical)
}

fn walk_workspace(
    root: &Path,
    current: &Path,
    canonical_root: &Path,
) -> Result<(), EnvironmentError> {
    const IGNORED: &[&str] = &[".git", ".devenv", "node_modules", "target", ".cache"];
    let entries = fs::read_dir(current).map_err(|error| {
        builder_error(
            EnvironmentBlockerCode::EnvironmentPlanInvalid,
            format!("the project workspace cannot be read: {error}"),
        )
    })?;
    for entry in entries {
        let entry = entry.map_err(|error| {
            builder_error(
                EnvironmentBlockerCode::EnvironmentPlanInvalid,
                format!("the project workspace cannot be read: {error}"),
            )
        })?;
        let path = entry.path();
        let relative = path.strip_prefix(root).unwrap_or(&path);
        if relative.components().any(|component| {
            IGNORED
                .iter()
                .any(|ignored| component.as_os_str() == std::ffi::OsStr::new(*ignored))
        }) {
            continue;
        }
        let metadata = fs::symlink_metadata(&path).map_err(|error| {
            builder_error(
                EnvironmentBlockerCode::EnvironmentPlanInvalid,
                format!(
                    "workspace entry {} cannot be inspected: {error}",
                    path.display()
                ),
            )
        })?;
        if metadata.file_type().is_symlink() {
            let target = fs::canonicalize(&path).map_err(|error| {
                builder_error(
                    EnvironmentBlockerCode::EnvironmentPlanInvalid,
                    format!(
                        "workspace symlink {} cannot be resolved: {error}",
                        path.display()
                    ),
                )
            })?;
            if !target.starts_with(canonical_root) {
                return Err(builder_error(
                    EnvironmentBlockerCode::EnvironmentPlanInvalid,
                    format!("workspace symlink {} escapes the project", path.display()),
                ));
            }
            continue;
        }
        if metadata.is_dir() {
            walk_workspace(root, &path, canonical_root)?;
        }
    }
    Ok(())
}

pub fn validate_check(value: &Value) -> Result<BuilderCheck, EnvironmentError> {
    let check = require_mapping(value, "check")?;
    let check_id = require_str(check.get("checkId"), "check.checkId", 200)?;
    let empty = Value::String(String::new());
    let description = require_str(
        Some(check.get("description").unwrap_or(&empty)),
        &format!("check {check_id} description"),
        500,
    )?;
    if description.trim().is_empty() {
        return Err(builder_error(
            EnvironmentBlockerCode::EnvironmentSpecInvalid,
            format!("check {check_id} has no description"),
        ));
    }
    let null = Value::Null;
    let argv = require_list(check.get("argv").unwrap_or(&null), "check.argv")?;
    if argv.is_empty() || argv.len() > MAX_ARGV {
        return Err(builder_error(
            EnvironmentBlockerCode::EnvironmentPlanInvalid,
            format!("check {check_id} has an invalid argv vector"),
        ));
    }
    let mut command = Vec::with_capacity(argv.len());
    for argument in argv {
        let Some(argument) = argument.as_str() else {
            return Err(builder_error(
                EnvironmentBlockerCode::EnvironmentPlanInvalid,
                format!("check {check_id} has an invalid argv value"),
            ));
        };
        if argument.chars().count() > MAX_ARG_CHARS || argument.contains('\0') {
            return Err(builder_error(
                EnvironmentBlockerCode::EnvironmentPlanInvalid,
                format!("check {check_id} has an invalid argv value"),
            ));
        }
        command.push(argument.to_owned());
    }
    let dot = Value::String(".".to_owned());
    let cwd = require_str(Some(check.get("cwd").unwrap_or(&dot)), "check.cwd", 512)?;
    if cwd != "." {
        safe_relative_path(&cwd).map_err(|error| {
            builder_error(
                EnvironmentBlockerCode::EnvironmentPlanInvalid,
                format!("check {check_id} cwd: {error}"),
            )
        })?;
    }
    let timeout = require_int(check.get("timeoutSecs"), "check.timeoutSecs")?;
    if !(MIN_TIMEOUT_SECS..=MAX_TIMEOUT_SECS).contains(&timeout) {
        return Err(builder_error(
            EnvironmentBlockerCode::EnvironmentResourceLimit,
            format!("check {check_id} timeout is outside policy"),
        ));
    }
    let expect_exit = match check.get("expectExit") {
        Some(value) => require_int(Some(value), "check.expectExit")?,
        None => 0,
    };
    if !(-255..=255).contains(&expect_exit) {
        return Err(builder_error(
            EnvironmentBlockerCode::EnvironmentPlanInvalid,
            format!("check {check_id} has an invalid expected exit"),
        ));
    }
    Ok(BuilderCheck {
        check_id,
        description,
        argv: command,
        cwd,
        timeout_secs: timeout as u32,
        expect_exit: expect_exit as i32,
    })
}

pub fn validate_environment_digest(
    spec: &Value,
    plan: &Value,
    user: &str,
) -> Result<String, EnvironmentError> {
    let files: Vec<Value> = plan
        .get("files")
        .and_then(Value::as_array)
        .map(|files| {
            files
                .iter()
                .map(|entry| {
                    serde_json::json!({
                        "path": entry.get("path").cloned().unwrap_or(Value::Null),
                        "sha256": entry.get("sha256").cloned().unwrap_or(Value::Null),
                        "origin": entry.get("origin").cloned().unwrap_or(Value::Null),
                    })
                })
                .collect()
        })
        .unwrap_or_default();
    let content = serde_json::json!({
        "schemaVersion": SCHEMA_VERSION,
        "specSha256": spec.get("specSha256").cloned().unwrap_or(Value::Null),
        "planSha256": plan.get("planSha256").cloned().unwrap_or(Value::Null),
        "platform": spec.get("platform").cloned().unwrap_or(Value::Null),
        "nixVersion": spec.get("nixVersion").cloned().unwrap_or(Value::Null),
        "devenvVersion": spec.get("devenvVersion").cloned().unwrap_or(Value::Null),
        "nixpkgs": plan.get("nix").and_then(|nix| nix.get("nixpkgs")).cloned().unwrap_or(Value::Null),
        "inputs": plan.get("nix").and_then(|nix| nix.get("inputs")).cloned().unwrap_or(Value::Array(Vec::new())),
        "files": files,
        "packages": plan.get("packages").cloned().unwrap_or(Value::Array(Vec::new())),
        "licenses": plan.get("licenseInventory").and_then(|inventory| inventory.get("inventorySha256")).cloned().unwrap_or(Value::Null),
        "sbom": plan.get("licenseInventory").and_then(|inventory| inventory.get("sbomSha256")).cloned().unwrap_or(Value::Null),
        "builderPolicyRevision": BUILDER_POLICY_REVISION,
        "user": user,
    });
    sha256_json(&content).map_err(|error| {
        builder_error(
            EnvironmentBlockerCode::EnvironmentSpecInvalid,
            format!("cannot hash the environment digest: {error}"),
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn resources_are_bounded() {
        let value = serde_json::json!({
            "cpu": 2,
            "memoryMiB": 4096,
            "diskMiB": 10240,
            "pids": 512,
            "timeoutSecs": 1800,
        });
        assert_eq!(validate_resources(&value).unwrap().cpu, 2);
        let value = serde_json::json!({
            "cpu": 0,
            "memoryMiB": 4096,
            "diskMiB": 10240,
            "pids": 512,
            "timeoutSecs": 1800,
        });
        assert_eq!(
            validate_resources(&value).unwrap_err().code,
            EnvironmentBlockerCode::EnvironmentResourceLimit
        );
    }

    #[test]
    fn network_requires_offline_build_and_broker_fetch() {
        let value = serde_json::json!({
            "build": "NONE",
            "fetch": "BROKER",
            "fetchAllowlist": ["https://cache.nixos.org"],
        });
        assert_eq!(validate_network(&value).unwrap().fetch_allowlist.len(), 1);
        let value = serde_json::json!({
            "build": "HOST",
            "fetch": "BROKER",
            "fetchAllowlist": [],
        });
        assert_eq!(
            validate_network(&value).unwrap_err().code,
            EnvironmentBlockerCode::EnvironmentNetworkDenied
        );
    }

    #[test]
    fn pinned_urls_require_an_exact_revision_or_hash() {
        assert!(
            validate_pinned_url(
                "github:NixOS/nixpkgs/ac62194c3917d5f474c1a844b6fd6da2db95077d",
                "input",
                false
            )
            .is_ok()
        );
        assert!(validate_pinned_url("github:NixOS/nixpkgs/main", "input", false).is_err());
    }

    #[test]
    fn dynamic_config_and_aliased_import_are_rejected() {
        assert!(reject_dynamic_config_ast("config = args;", "flake.nix").is_err());
        assert!(
            reject_dynamic_config_ast("config = { allowUnfree = true; };", "flake.nix").is_ok()
        );
        assert!(reject_computed_nixpkgs_import("import nixpkgs args", "flake.nix").is_err());
        assert!(
            reject_computed_nixpkgs_import(
                "import nixpkgs { config = { allowUnfree = true; }; }",
                "flake.nix"
            )
            .is_ok()
        );
        assert!(
            reject_dynamic_config_ast("config = { a = 1; } // { b = 2; };", "flake.nix").is_ok()
        );
        assert!(reject_dynamic_config_ast("config = { \"${key}\" = 1; };", "flake.nix").is_err());
        assert!(
            reject_computed_nixpkgs_import(
                "let f = import; in f nixpkgs { config = {}; }",
                "flake.nix"
            )
            .is_err()
        );
    }

    #[test]
    fn explicit_null_or_non_string_fetch_network_is_denied() {
        for body in [r#"{"fetchNetwork": null}"#, r#"{"fetchNetwork": 5}"#] {
            let request = super::super::request::parse_request(body).unwrap();
            let error =
                validate_fetch_policy(&request, &Value::Object(Default::default()), "check")
                    .unwrap_err();
            assert_eq!(error.code, EnvironmentBlockerCode::EnvironmentNetworkDenied);
        }
    }

    #[test]
    fn secret_environment_names_are_rejected() {
        let error =
            validate_secrets(&[], &[("GITHUB_TOKEN".to_owned(), "x".to_owned())]).unwrap_err();
        assert_eq!(
            error.code,
            EnvironmentBlockerCode::EnvironmentSecretDetected
        );
    }

    fn policy_snapshot_value(allowed: &[&str], denied: &[&str], allow_unfree: bool) -> Value {
        serde_json::json!({
            "allowed": allowed,
            "denied": denied,
            "allowUnfree": allow_unfree,
        })
    }

    fn plan_with_policy(policy: Value) -> Value {
        let snapshot: LicensePolicySnapshot = serde_json::from_value(policy.clone()).unwrap();
        serde_json::json!({
            "licenseInventory": {
                "schemaVersion": 1,
                "policyRevision": LICENSE_POLICY_REVISION,
                "catalogSha256": default_catalog_sha256(),
                "policySha256": policy_sha256(&snapshot),
                "licensePolicy": policy,
                "entries": [],
                "overrides": [],
                "blockers": [],
                "inventorySha256": "a".repeat(64),
                "sbomSha256": "b".repeat(64),
            }
        })
    }

    fn spec_with_policy(policy: Value) -> Value {
        let snapshot: LicensePolicySnapshot = serde_json::from_value(policy.clone()).unwrap();
        serde_json::json!({
            "licensePolicy": policy,
            "licensePolicySha256": policy_sha256(&snapshot),
            "licenseCatalogSha256": default_catalog_sha256(),
            "licenseInventorySha256": "a".repeat(64),
            "sbomSha256": "b".repeat(64),
        })
    }

    #[test]
    fn builder_requires_frozen_policy_snapshot_and_exact_hashes() {
        let policy = policy_snapshot_value(&["MIT"], &[], false);
        let plan = plan_with_policy(policy.clone());
        let parsed = validate_plan_license_policy(&plan).unwrap();
        assert_eq!(parsed.allowed, vec!["MIT".to_owned()]);

        let mut tampered_hash = plan.clone();
        tampered_hash["licenseInventory"]["policySha256"] = json!("0".repeat(64));
        assert_eq!(
            validate_plan_license_policy(&tampered_hash)
                .unwrap_err()
                .code,
            EnvironmentBlockerCode::EnvironmentHashMismatch
        );

        let mut tampered_catalog = plan.clone();
        tampered_catalog["licenseInventory"]["catalogSha256"] = json!("0".repeat(64));
        assert_eq!(
            validate_plan_license_policy(&tampered_catalog)
                .unwrap_err()
                .code,
            EnvironmentBlockerCode::EnvironmentHashMismatch
        );

        let mut missing_policy = plan.clone();
        missing_policy["licenseInventory"]
            .as_object_mut()
            .unwrap()
            .remove("licensePolicy");
        assert_eq!(
            validate_plan_license_policy(&missing_policy)
                .unwrap_err()
                .code,
            EnvironmentBlockerCode::EnvironmentPlanInvalid
        );

        let invalid_policy = policy_snapshot_value(&["MIT", "MIT"], &[], false);
        let mut invalid_plan = plan_with_policy(policy.clone());
        invalid_plan["licenseInventory"]["licensePolicy"] = invalid_policy;
        assert_eq!(
            validate_plan_license_policy(&invalid_plan)
                .unwrap_err()
                .code,
            EnvironmentBlockerCode::EnvironmentPlanInvalid
        );

        let spec = spec_with_policy(policy.clone());
        assert!(validate_spec_license_policy(&spec).is_ok());
        let mut missing_spec = spec.clone();
        missing_spec
            .as_object_mut()
            .unwrap()
            .remove("licensePolicy");
        assert_eq!(
            validate_spec_license_policy(&missing_spec)
                .unwrap_err()
                .code,
            EnvironmentBlockerCode::EnvironmentSpecInvalid
        );
        let mut bad_spec = spec;
        bad_spec["licensePolicySha256"] = json!("0".repeat(64));
        assert_eq!(
            validate_spec_license_policy(&bad_spec).unwrap_err().code,
            EnvironmentBlockerCode::EnvironmentHashMismatch
        );
    }

    fn inventory_plan(policy: Value, entries: Vec<Value>, packages: Vec<Value>) -> (Value, Value) {
        let mut plan = plan_with_policy(policy.clone());
        plan["licenseInventory"]["entries"] = Value::Array(entries);
        plan["packages"] = Value::Array(packages);
        (spec_with_policy(policy), plan)
    }

    #[test]
    fn builder_license_inventory_and_closure_follow_the_frozen_project_policy() {
        let mit_policy = policy_snapshot_value(&["MIT"], &[], false);
        let mit_entry = json!({
            "name": "sample", "version": "1.0.0", "license": "MIT",
            "source": "nixpkgs", "sha256": "", "unfree": false,
            "ownerOverrideId": null, "attribution": ""
        });
        let mit_package = json!({
            "name": "sample", "version": "1.0.0", "license": "MIT",
            "source": "nixpkgs", "attr": "sample", "sha256": "", "unfree": false,
            "attribution": ""
        });
        let (spec, plan) = inventory_plan(
            mit_policy.clone(),
            vec![mit_entry.clone()],
            vec![mit_package.clone()],
        );
        assert!(validate_license_inventory(&spec, &plan).is_ok());

        let gpl_entry = json!({
            "name": "sample", "version": "1.0.0", "license": "GPL-3.0-or-later",
            "source": "nixpkgs", "sha256": "", "unfree": false,
            "ownerOverrideId": null, "attribution": ""
        });
        let gpl_package = json!({
            "name": "sample", "version": "1.0.0", "license": "GPL-3.0-or-later",
            "source": "nixpkgs", "attr": "sample", "sha256": "", "unfree": false,
            "attribution": ""
        });
        let (gpl_spec, gpl_plan) = inventory_plan(
            mit_policy.clone(),
            vec![gpl_entry.clone()],
            vec![gpl_package.clone()],
        );
        assert_eq!(
            validate_license_inventory(&gpl_spec, &gpl_plan)
                .unwrap_err()
                .code,
            EnvironmentBlockerCode::EnvironmentLicenseUnknown
        );

        let denied_policy = policy_snapshot_value(&["MIT"], &["MIT"], false);
        let (denied_spec, denied_plan) = inventory_plan(
            denied_policy.clone(),
            vec![mit_entry.clone()],
            vec![mit_package.clone()],
        );
        assert_eq!(
            validate_license_inventory(&denied_spec, &denied_plan)
                .unwrap_err()
                .code,
            EnvironmentBlockerCode::EnvironmentLicenseDenied
        );

        let other_policy = policy_snapshot_value(&["MIT", "Apache-2.0"], &[], false);
        let (mismatch_spec, mismatch_plan) =
            inventory_plan(mit_policy.clone(), vec![mit_entry], vec![mit_package]);
        let mut mismatch_spec = mismatch_spec;
        let other = spec_with_policy(other_policy);
        mismatch_spec["licensePolicy"] = other["licensePolicy"].clone();
        mismatch_spec["licensePolicySha256"] = other["licensePolicySha256"].clone();
        assert_eq!(
            validate_license_inventory(&mismatch_spec, &mismatch_plan)
                .unwrap_err()
                .code,
            EnvironmentBlockerCode::EnvironmentHashMismatch
        );

        let closure_gpl = json!([{
            "path": format!("/nix/store/{}-sample-1.0.0", "a".repeat(32)),
            "name": "sample", "version": "1.0.0", "license": "GPL-3.0-or-later",
            "unfree": false
        }]);
        let parsed_mit: LicensePolicySnapshot = serde_json::from_value(mit_policy).unwrap();
        assert_eq!(
            validate_closure_licenses(&closure_gpl, &parsed_mit)
                .unwrap_err()
                .code,
            EnvironmentBlockerCode::EnvironmentLicenseUnknown
        );
        let parsed_gpl: LicensePolicySnapshot =
            serde_json::from_value(policy_snapshot_value(&["GPL-3.0-or-later"], &[], false))
                .unwrap();
        assert!(validate_closure_licenses(&closure_gpl, &parsed_gpl).is_ok());

        let closure_unfree = json!([{
            "path": format!("/nix/store/{}-sample-1.0.0", "a".repeat(32)),
            "name": "sample", "version": "1.0.0", "license": "MIT",
            "unfree": true
        }]);
        assert_eq!(
            validate_closure_licenses(&closure_unfree, &parsed_mit)
                .unwrap_err()
                .code,
            EnvironmentBlockerCode::EnvironmentUnfreeRequiresOwner
        );
        let parsed_unfree: LicensePolicySnapshot =
            serde_json::from_value(policy_snapshot_value(&["MIT"], &[], true)).unwrap();
        assert!(validate_closure_licenses(&closure_unfree, &parsed_unfree).is_ok());
    }

    #[test]
    fn builder_unfree_policy_requires_policy_and_owner_override() {
        let mit_entry = json!({
            "name": "proprietary", "version": "1.0.0", "license": "MIT",
            "source": "nixpkgs", "sha256": "", "unfree": true,
            "ownerOverrideId": "override-1", "attribution": ""
        });
        let mit_package = json!({
            "name": "proprietary", "version": "1.0.0", "license": "MIT",
            "source": "nixpkgs", "attr": "proprietary", "sha256": "",
            "unfree": true, "attribution": ""
        });
        let closure = json!({"package": "proprietary", "version": "1.0.0",
            "license": "MIT", "reason": "Owner approved exactly",
            "decisionId": "decision-1"});

        let blocked = policy_snapshot_value(&["MIT"], &[], false);
        let (spec, plan) = inventory_plan(
            blocked.clone(),
            vec![mit_entry.clone()],
            vec![mit_package.clone()],
        );
        let mut plan = plan;
        plan["licenseInventory"]["overrides"] = json!([closure.clone()]);
        assert_eq!(
            validate_license_inventory(&spec, &plan).unwrap_err().code,
            EnvironmentBlockerCode::EnvironmentLicenseDenied
        );

        let allowed = policy_snapshot_value(&["MIT"], &[], true);
        let (spec, plan) = inventory_plan(
            allowed.clone(),
            vec![mit_entry.clone()],
            vec![mit_package.clone()],
        );
        let mut plan = plan;
        plan["licenseInventory"]["overrides"] = json!([closure]);
        assert!(validate_license_inventory(&spec, &plan).is_ok());

        let no_override = inventory_plan(allowed, vec![mit_entry], vec![mit_package]);
        assert_eq!(
            validate_license_inventory(&no_override.0, &no_override.1)
                .unwrap_err()
                .code,
            EnvironmentBlockerCode::EnvironmentUnfreeRequiresOwner
        );
    }
}
