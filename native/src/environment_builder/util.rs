//! Deterministic helpers shared by the Rust environment builder.
//!
//! These functions are a behavior-preserving port of
//! `deploy/environment-builder/environment_builder/util.py`. They never decide
//! policy: they only format, hash, redact and write builder-local evidence.

use std::fs;
use std::io::{self, Write};
use std::path::Path;
use std::sync::OnceLock;

use chrono::{SecondsFormat, Utc};
use regex::Regex;
use serde::Serialize;
use serde_json::Value;
use sha2::{Digest, Sha256};

use crate::planning::environment::{EnvironmentBlockerCode, EnvironmentError};

// Single source of truth: these are Core's typed environment constants, not
// builder-local copies. The builder must not drift from the frozen contract.
pub use crate::planning::environment::{
    DEFAULT_PLATFORM, ENVIRONMENT_POLICY_REVISION as BUILDER_POLICY_REVISION,
    ENVIRONMENT_SCHEMA_VERSION as SCHEMA_VERSION, LICENSE_POLICY_REVISION,
};

pub const REDACTED: &str = "[REDACTED]";

/// Environment variables that may cross into a Nix/devenv child process.
///
/// Port of `environment_without_secrets` in the Python builder. Anything not in
/// this narrow allowlist (tokens, provider credentials, GitHub credentials,
/// SSH agents) is dropped instead of being inherited by project code.
const KEPT_CHILD_ENVIRONMENT: &[&str] = &[
    "PATH",
    "HOME",
    "TMPDIR",
    "TMP",
    "LANG",
    "LC_ALL",
    "TERM",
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

pub(crate) fn secret_patterns() -> &'static [Regex] {
    static PATTERNS: OnceLock<Vec<Regex>> = OnceLock::new();
    PATTERNS.get_or_init(|| {
        vec![
            Regex::new(r"AKIA[0-9A-Z]{16}").expect("static AWS access-key pattern"),
            Regex::new(r"gh[pousr]_[A-Za-z0-9_]{20,}").expect("static GitHub token pattern"),
            Regex::new(r"github_pat_[A-Za-z0-9_]{20,}").expect("static GitHub PAT pattern"),
            Regex::new(r"sk-[A-Za-z0-9]{20,}").expect("static API-key pattern"),
            Regex::new(r"-----BEGIN [A-Z ]*PRIVATE KEY-----").expect("static private-key pattern"),
            Regex::new(r#"(?i)(password|secret|token)\s*=\s*['"]?[A-Za-z0-9_\-]{12,}"#)
                .expect("static assignment secret pattern"),
        ]
    })
}

/// Remove secret-shaped values from diagnostics and logs.
pub fn redact(value: &str) -> String {
    let mut result = value.to_owned();
    for pattern in secret_patterns() {
        result = pattern.replace_all(&result, REDACTED).into_owned();
    }
    result
}

/// A fail-closed builder error with a stable Core blocker code.
pub fn builder_error(code: EnvironmentBlockerCode, message: impl Into<String>) -> EnvironmentError {
    let message = message.into();
    EnvironmentError::new(code, redact(&message))
}

pub fn sha256_bytes(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

/// Python `bounded_text`: stripped, non-empty, character-bounded and
/// control-free except for newline and tab.
pub(crate) fn bounded_text(value: &str, limit: usize) -> Result<String, String> {
    let text = value.trim();
    if text.is_empty() {
        return Err("expected a non-empty string".into());
    }
    if text.chars().count() > limit {
        return Err(format!("string exceeds {limit} characters"));
    }
    if text
        .chars()
        .any(|character| character < '\u{20}' && character != '\n' && character != '\t')
    {
        return Err("string contains control characters".into());
    }
    Ok(text.to_owned())
}

/// Python `safe_relative_path`: normalized relative path with no hidden
/// components except the three reviewed dotfiles.
pub(crate) fn safe_relative_path(value: &str) -> Result<String, String> {
    let text = bounded_text(value, 512)?;
    if text.starts_with('/') {
        return Err("path must be relative".into());
    }
    let mut parts = Vec::new();
    for part in text.split('/') {
        if part.is_empty() || part == "." || part == ".." {
            return Err("path must not contain empty, '.' or '..' components".into());
        }
        if part.starts_with('.') && !matches!(part, ".nvmrc" | ".python-version" | ".tool-versions")
        {
            return Err("hidden path components are not accepted in environment files".into());
        }
        parts.push(part);
    }
    let normalized = parts.join("/");
    if normalized != text {
        return Err("path is not normalized".into());
    }
    Ok(normalized)
}

pub fn sha256_text(value: &str) -> String {
    sha256_bytes(value.as_bytes())
}

/// Recursively sort every object key.
///
/// A plain `serde_json::to_string(&struct)` emits fields in declaration order,
/// not the `sort_keys=True` order the Python builder uses for content hashes
/// and wire output. Converting to `Value` and sorting every object explicitly
/// makes the ordering independent of struct layout and of the `serde_json`
/// `preserve_order` feature. Arrays keep their order, matching Python.
fn sorted_value<T: Serialize + ?Sized>(value: &T) -> Result<Value, serde_json::Error> {
    serde_json::to_value(value).map(sort_json)
}

fn sort_json(value: Value) -> Value {
    match value {
        Value::Object(map) => {
            let mut entries: Vec<(String, Value)> = map
                .into_iter()
                .map(|(key, value)| (key, sort_json(value)))
                .collect();
            entries.sort_by(|left, right| left.0.cmp(&right.0));
            Value::Object(entries.into_iter().collect())
        }
        Value::Array(items) => Value::Array(items.into_iter().map(sort_json).collect()),
        other => other,
    }
}

/// Compact, deterministic JSON used for content hashes.
///
/// Matches Python's
/// `json.dumps(..., ensure_ascii=False, separators=(",", ":"), sort_keys=True)`.
pub fn canonical_json<T: Serialize + ?Sized>(value: &T) -> Result<String, serde_json::Error> {
    serde_json::to_string(&sorted_value(value)?)
}

pub fn sha256_json<T: Serialize + ?Sized>(value: &T) -> Result<String, serde_json::Error> {
    canonical_json(value).map(|text| sha256_text(&text))
}

/// Python-compatible `json.dumps(value, indent=2, sort_keys=True) + "\n"`.
pub fn pretty_json<T: Serialize + ?Sized>(value: &T) -> Result<String, serde_json::Error> {
    let mut text = serde_json::to_string_pretty(&sorted_value(value)?)?;
    text.push('\n');
    Ok(text)
}

/// Python-compatible single-line `json.dumps(value, sort_keys=True)`.
///
/// Python's default separators are `", "` and `": "`. `serde_json`'s compact
/// formatter omits those spaces, so a tiny formatter restores the exact wire
/// shape while the sorted `Value` guarantees key order.
pub fn json_spaced<T: Serialize + ?Sized>(value: &T) -> Result<String, serde_json::Error> {
    let value = sorted_value(value)?;
    let mut output = Vec::new();
    let mut serializer = serde_json::Serializer::with_formatter(&mut output, SpacedFormatter);
    value.serialize(&mut serializer)?;
    String::from_utf8(output)
        .map_err(|error| serde_json::Error::io(io::Error::new(io::ErrorKind::InvalidData, error)))
}

/// Python `json.dumps(..., ensure_ascii=True)` escaping for non-ASCII text.
pub(crate) fn ensure_ascii(text: &str) -> String {
    let mut output = String::with_capacity(text.len());
    for character in text.chars() {
        if character.is_ascii() {
            output.push(character);
        } else {
            let mut units = [0u16; 2];
            for unit in character.encode_utf16(&mut units) {
                output.push_str(&format!("\\u{unit:04x}"));
            }
        }
    }
    output
}

/// Sorted single-line JSON with Python's default `ensure_ascii=True` stdout bytes.
pub fn json_spaced_ascii<T: Serialize + ?Sized>(value: &T) -> Result<String, serde_json::Error> {
    json_spaced(value).map(|text| ensure_ascii(&text))
}

struct SpacedFormatter;

impl serde_json::ser::Formatter for SpacedFormatter {
    fn begin_array_value<W>(&mut self, writer: &mut W, first: bool) -> io::Result<()>
    where
        W: ?Sized + Write,
    {
        if first {
            Ok(())
        } else {
            writer.write_all(b", ")
        }
    }

    fn begin_object_key<W>(&mut self, writer: &mut W, first: bool) -> io::Result<()>
    where
        W: ?Sized + Write,
    {
        if first {
            Ok(())
        } else {
            writer.write_all(b", ")
        }
    }

    fn begin_object_value<W>(&mut self, writer: &mut W) -> io::Result<()>
    where
        W: ?Sized + Write,
    {
        writer.write_all(b": ")
    }
}

/// Write pretty, sorted JSON with the builder's private file mode.
pub fn write_json<T: Serialize>(path: &Path, value: &T, mode: u32) -> Result<(), io::Error> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let text = pretty_json(value).map_err(io::Error::other)?;
    fs::write(path, text)?;
    set_private_mode(path, mode)
}

fn set_private_mode(path: &Path, mode: u32) -> Result<(), io::Error> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(path, fs::Permissions::from_mode(mode))?;
    }
    #[cfg(not(unix))]
    {
        let _ = (path, mode);
    }
    Ok(())
}

pub fn now_rfc3339() -> String {
    Utc::now().to_rfc3339_opts(SecondsFormat::Secs, true)
}

pub fn receipt_id() -> String {
    uuid::Uuid::new_v4().to_string()
}

/// Lowercase SHA-256 hex, matching the Python builder's strict predicate.
pub fn is_sha256(value: &str) -> bool {
    value.len() == 64 && value.bytes().all(is_lower_hex)
}

/// `sha256:<64 lowercase hex>` image digest.
pub fn is_digest(value: &str) -> bool {
    value.len() == 71 && value.starts_with("sha256:") && value[7..].bytes().all(is_lower_hex)
}

pub fn is_git_revision(value: &str) -> bool {
    matches!(value.len(), 40 | 64) && value.bytes().all(is_lower_hex)
}

fn is_lower_hex(byte: u8) -> bool {
    byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte)
}

/// Keep only the narrow child-process environment allowlist.
pub fn filter_environment<I>(variables: I) -> Vec<(String, String)>
where
    I: IntoIterator<Item = (String, String)>,
{
    variables
        .into_iter()
        .filter(|(name, _)| KEPT_CHILD_ENVIRONMENT.contains(&name.as_str()))
        .collect()
}

/// Current process environment reduced to the same narrow allowlist.
pub fn child_environment() -> Vec<(String, String)> {
    filter_environment(std::env::vars())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn redacts_each_secret_shape() {
        let aws = format!("AKIA{}", "A".repeat(16));
        let github = format!("ghp_{}", "a".repeat(24));
        let assignment = "password = abcdefghijklmnop";
        let text = format!("{aws} {github} {assignment}");
        let redacted = redact(&text);
        assert!(!redacted.contains("AKIA"));
        assert!(!redacted.contains("ghp_"));
        assert!(!redacted.contains("abcdefghijklmnop"));
        assert!(redacted.contains(REDACTED));
    }

    #[test]
    fn leaves_ordinary_diagnostics_unchanged() {
        assert_eq!(redact("error: missing package"), "error: missing package");
    }

    #[test]
    fn strict_hash_predicates_reject_uppercase_and_wrong_lengths() {
        assert!(is_sha256(&"a".repeat(64)));
        assert!(!is_sha256(&"A".repeat(64)));
        assert!(!is_sha256(&"a".repeat(63)));
        assert!(is_digest(&format!("sha256:{}", "b".repeat(64))));
        assert!(!is_digest(&format!("SHA256:{}", "b".repeat(64))));
        assert!(is_git_revision(&"c".repeat(40)));
        assert!(!is_git_revision(&"c".repeat(41)));
    }

    #[test]
    fn canonical_json_sorts_keys_without_spaces() {
        let value = serde_json::json!({"b": 2, "a": 1});
        assert_eq!(canonical_json(&value).unwrap(), r#"{"a":1,"b":2}"#);
    }

    #[test]
    fn spaced_json_matches_python_default_separators() {
        let value = serde_json::json!({"b": [1, 2], "a": 1});
        assert_eq!(json_spaced(&value).unwrap(), r#"{"a": 1, "b": [1, 2]}"#);
    }

    #[test]
    fn pretty_json_matches_python_indent_two() {
        let value = serde_json::json!({"b": 2, "a": 1});
        assert_eq!(
            pretty_json(&value).unwrap(),
            "{\n  \"a\": 1,\n  \"b\": 2\n}\n"
        );
    }

    #[derive(Serialize)]
    struct Unordered {
        z: u8,
        a: u8,
    }

    #[test]
    fn struct_fields_are_sorted_before_serialization() {
        assert_eq!(
            json_spaced(&Unordered { z: 2, a: 1 }).unwrap(),
            r#"{"a": 1, "z": 2}"#
        );
        assert_eq!(
            canonical_json(&Unordered { z: 2, a: 1 }).unwrap(),
            r#"{"a":1,"z":2}"#
        );
    }

    #[test]
    fn nested_canonical_json_sorts_every_object() {
        let value = serde_json::json!({
            "z": {"b": 2, "a": 1},
            "a": [{"d": 4, "c": 5}, 3],
        });
        assert_eq!(
            canonical_json(&value).unwrap(),
            r#"{"a":[{"c":5,"d":4},3],"z":{"a":1,"b":2}}"#
        );
    }

    #[test]
    fn child_environment_drops_credentials() {
        let filtered = filter_environment(vec![
            ("PATH".into(), "/bin".into()),
            ("GITHUB_TOKEN".into(), "secret".into()),
            ("FACTORY_RUNTIME_BROKER_TOKEN".into(), "secret".into()),
        ]);
        assert_eq!(filtered, vec![("PATH".into(), "/bin".into())]);
    }
}
