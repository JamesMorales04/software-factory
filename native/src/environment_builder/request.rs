//! Builder request parsing, descriptor and tool-version probes.
//!
//! Port of the request/descriptor/self-test portion of the retired Python
//! builder's `cli.py`. Spec and plan validation remains a later slice; the
//! request keeps them as JSON so this
//! slice does not invent a second authority or silently narrow the contract.

use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::time::Duration;

use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::planning::environment::{
    EnvironmentBlockerCode, EnvironmentBuilderStatus, EnvironmentError,
};

use super::process::{CaptureLimits, CommandSpec, run_captured};
use super::util::{
    BUILDER_POLICY_REVISION, DEFAULT_PLATFORM, SCHEMA_VERSION, builder_error, child_environment,
};

const MAX_TOOL_OUTPUT_BYTES: usize = 64 * 1024;
const TOOL_TIMEOUT: Duration = Duration::from_secs(60);

/// Exact descriptor wire shape emitted by the Python builder.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Descriptor {
    pub image: String,
    pub digest: String,
    pub platform: String,
    pub policy_revision: String,
    pub status: EnvironmentBuilderStatus,
}

/// Builder request envelope. Unknown fields stay accepted, as in Python.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BuilderRequest {
    #[serde(default = "default_schema_version")]
    pub schema_version: u32,
    #[serde(default)]
    pub spec: Option<Value>,
    #[serde(default)]
    pub plan: Option<Value>,
    #[serde(default)]
    pub check: Option<Value>,
    #[serde(default)]
    pub receipt: Option<Value>,
    #[serde(default)]
    pub workspace: Option<String>,
    #[serde(default)]
    pub run_dir: Option<String>,
    #[serde(default)]
    pub output_dir: Option<String>,
    #[serde(default, deserialize_with = "deserialize_nullable_value")]
    pub fetch_network: Option<Value>,
    #[serde(default)]
    pub fetch_proxy: Option<String>,
    #[serde(default)]
    pub fetch_policy: Option<Value>,
    #[serde(default)]
    pub license_decisions: Option<Value>,
    #[serde(default)]
    pub install_tool: Option<Value>,
    #[serde(default, rename = "toolStorePaths")]
    pub tool_store_paths: Vec<String>,
    #[serde(default)]
    pub environment_revision_sha256: String,
    #[serde(default)]
    pub environment_revision_seq: u32,
}

fn default_schema_version() -> u32 {
    SCHEMA_VERSION
}

/// Distinguish an absent `fetchNetwork` from any explicit JSON value.
///
/// Python's `request.get("fetchNetwork", "none")` preserves an explicit null,
/// number or object and then fails the string/network check with
/// `ENVIRONMENT_NETWORK_DENIED`. A typed `Option<String>` would turn some of
/// those into a request parse error, so keep the raw value and reject it in
/// policy.
fn deserialize_nullable_value<'de, D>(deserializer: D) -> Result<Option<Value>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    Ok(Some(Value::deserialize(deserializer)?))
}

impl BuilderRequest {
    pub fn license_decisions(&self) -> Vec<Value> {
        match &self.license_decisions {
            Some(Value::Array(values)) => values.clone(),
            _ => Vec::new(),
        }
    }
}

pub fn descriptor_from(mut get: impl FnMut(&str) -> Option<String>) -> Descriptor {
    let image = get("FACTORY_ENVIRONMENT_BUILDER_IMAGE")
        .unwrap_or_default()
        .trim()
        .to_owned();
    let digest = get("FACTORY_ENVIRONMENT_BUILDER_DIGEST")
        .unwrap_or_default()
        .trim()
        .to_owned();
    // Python's `_env(name, default)` uses the default only when the variable is
    // absent; a present-but-empty value stays empty after `.strip()`.
    let platform = get("FACTORY_ENVIRONMENT_BUILDER_PLATFORM")
        .map(|value| value.trim().to_owned())
        .unwrap_or_else(|| DEFAULT_PLATFORM.to_owned());
    let policy_revision = get("FACTORY_ENVIRONMENT_BUILDER_POLICY_REVISION")
        .map(|value| value.trim().to_owned())
        .unwrap_or_else(|| BUILDER_POLICY_REVISION.to_owned());
    let status = if image.is_empty()
        || digest.is_empty()
        || crate::runtime_config::validate_platform_token(&platform).is_err()
    {
        EnvironmentBuilderStatus::Unavailable
    } else {
        EnvironmentBuilderStatus::Ready
    };
    Descriptor {
        image,
        digest,
        platform,
        policy_revision,
        status,
    }
}

pub fn descriptor() -> Descriptor {
    descriptor_from(|name| std::env::var(name).ok())
}

pub fn load_request(source: &str) -> Result<BuilderRequest, EnvironmentError> {
    let text = if source == "-" {
        let mut text = String::new();
        std::io::stdin()
            .read_to_string(&mut text)
            .map_err(|error| {
                builder_error(
                    EnvironmentBlockerCode::EnvironmentSpecInvalid,
                    format!("cannot read the build request: {error}"),
                )
            })?;
        text
    } else {
        std::fs::read_to_string(source).map_err(|error| {
            builder_error(
                EnvironmentBlockerCode::EnvironmentSpecInvalid,
                format!("cannot read the build request: {error}"),
            )
        })?
    };
    parse_request(&text)
}

pub fn parse_request(text: &str) -> Result<BuilderRequest, EnvironmentError> {
    let value: Value = serde_json::from_str(text).map_err(|error| {
        builder_error(
            EnvironmentBlockerCode::EnvironmentSpecInvalid,
            format!("cannot read the build request: {error}"),
        )
    })?;
    if !value.is_object() {
        return Err(builder_error(
            EnvironmentBlockerCode::EnvironmentSpecInvalid,
            "the build request must be an object",
        ));
    }
    let request: BuilderRequest = serde_json::from_value(value).map_err(|error| {
        builder_error(
            EnvironmentBlockerCode::EnvironmentSpecInvalid,
            format!("cannot read the build request: {error}"),
        )
    })?;
    if request.schema_version != SCHEMA_VERSION {
        return Err(builder_error(
            EnvironmentBlockerCode::EnvironmentSpecInvalid,
            "unsupported builder request schema version",
        ));
    }
    Ok(request)
}

fn non_empty(value: Option<String>) -> Option<String> {
    value.filter(|value| !value.is_empty())
}

pub fn run_dir(
    request: &BuilderRequest,
    explicit: Option<&Path>,
) -> Result<PathBuf, EnvironmentError> {
    let raw = explicit
        .map(|path| path.to_string_lossy().into_owned())
        .filter(|value| !value.is_empty())
        .or_else(|| non_empty(request.run_dir.clone()))
        .or_else(|| non_empty(request.output_dir.clone()))
        .ok_or_else(|| {
            builder_error(
                EnvironmentBlockerCode::EnvironmentSpecInvalid,
                "the build request has no output directory",
            )
        })?;
    let path = PathBuf::from(raw);
    if !path.is_absolute() {
        return Err(builder_error(
            EnvironmentBlockerCode::EnvironmentSpecInvalid,
            "the output directory must be absolute",
        ));
    }
    std::fs::create_dir_all(&path).map_err(|error| {
        builder_error(
            EnvironmentBlockerCode::EnvironmentSpecInvalid,
            format!("cannot create the output directory: {error}"),
        )
    })?;
    Ok(path)
}

pub fn workspace(
    request: &BuilderRequest,
    explicit: Option<&Path>,
) -> Result<PathBuf, EnvironmentError> {
    let raw = explicit
        .map(|path| path.to_string_lossy().into_owned())
        .filter(|value| !value.is_empty())
        .or_else(|| non_empty(request.workspace.clone()))
        .unwrap_or_else(|| "/inputs/workspace".to_owned());
    let path = PathBuf::from(raw);
    if !path.is_absolute() {
        return Err(builder_error(
            EnvironmentBlockerCode::EnvironmentSpecInvalid,
            "the project workspace must be absolute",
        ));
    }
    Ok(path)
}

fn version_pattern(pattern: &'static str) -> &'static Regex {
    static NIX: OnceLock<Regex> = OnceLock::new();
    static DEVENV: OnceLock<Regex> = OnceLock::new();
    if pattern == NIX_VERSION_PATTERN {
        NIX.get_or_init(|| Regex::new(pattern).expect("static Nix version pattern"))
    } else {
        DEVENV.get_or_init(|| Regex::new(pattern).expect("static devenv version pattern"))
    }
}

const NIX_VERSION_PATTERN: &str = r"nix \(Nix\) ([0-9]+\.[0-9]+\.[0-9]+)";
const DEVENV_VERSION_PATTERN: &str = r"devenv ([0-9]+\.[0-9]+\.[0-9]+)";

pub fn extract_version(output: &str, pattern: &'static str) -> Option<String> {
    version_pattern(pattern)
        .captures(output)
        .and_then(|captures| captures.get(1))
        .map(|matched| matched.as_str().to_owned())
}

fn tool_version(
    program: &str,
    argument: &str,
    pattern: &'static str,
    label: &str,
) -> Result<String, EnvironmentError> {
    let argv = vec![program.to_owned(), argument.to_owned()];
    let environment = child_environment();
    let captured = run_captured(&CommandSpec {
        argv: &argv,
        cwd: None,
        env: Some(environment.as_slice()),
        timeout: TOOL_TIMEOUT,
        limits: CaptureLimits {
            stdout: MAX_TOOL_OUTPUT_BYTES,
            stderr: MAX_TOOL_OUTPUT_BYTES,
            stderr_retain_tail: true,
            ..CaptureLimits::default()
        },
    })
    .map_err(|error| {
        builder_error(
            EnvironmentBlockerCode::EnvironmentBuilderUnavailable,
            format!("cannot start {program}: {error}"),
        )
    })?;
    if captured.timed_out {
        return Err(builder_error(
            EnvironmentBlockerCode::EnvironmentBuilderUnavailable,
            "environment command exceeded its wall-clock bound",
        ));
    }
    if captured.stdout_truncated {
        return Err(builder_error(
            EnvironmentBlockerCode::EnvironmentBuilderUnavailable,
            format!("{label} output exceeds its bound"),
        ));
    }
    let stdout = String::from_utf8_lossy(&captured.stdout);
    let stderr = String::from_utf8_lossy(&captured.stderr);
    let output = format!("{stdout}\n{stderr}");
    match extract_version(&output, pattern) {
        Some(version) if captured.returncode == 0 => Ok(version),
        _ => Err(builder_error(
            EnvironmentBlockerCode::EnvironmentBuilderUnavailable,
            format!("{label} did not report a pinned version"),
        )),
    }
}

pub fn nix_version() -> Result<String, EnvironmentError> {
    tool_version("nix", "--version", NIX_VERSION_PATTERN, "Nix")
}

pub fn devenv_version() -> Result<String, EnvironmentError> {
    tool_version("devenv", "--version", DEVENV_VERSION_PATTERN, "devenv")
}

/// Deterministic policy smoke test with no Nix build.
pub fn self_test() -> Result<Value, EnvironmentError> {
    let descriptor = descriptor();
    let nix_version = nix_version()?;
    let devenv_version = devenv_version()?;
    Ok(self_test_value(descriptor, &nix_version, &devenv_version))
}

pub fn self_test_value(descriptor: Descriptor, nix_version: &str, devenv_version: &str) -> Value {
    serde_json::json!({
        "schemaVersion": SCHEMA_VERSION,
        "builderPolicyRevision": BUILDER_POLICY_REVISION,
        "descriptor": descriptor,
        "nixVersion": nix_version,
        "devenvVersion": devenv_version,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn descriptor_requires_both_image_and_digest() {
        let ready = descriptor_from(|name| match name {
            "FACTORY_ENVIRONMENT_BUILDER_IMAGE" => Some("builder:dev".into()),
            "FACTORY_ENVIRONMENT_BUILDER_DIGEST" => Some(format!("sha256:{}", "a".repeat(64))),
            _ => None,
        });
        assert_eq!(ready.status, EnvironmentBuilderStatus::Ready);
        assert_eq!(ready.platform, DEFAULT_PLATFORM);
        assert_eq!(ready.policy_revision, BUILDER_POLICY_REVISION);

        let unavailable = descriptor_from(|name| match name {
            "FACTORY_ENVIRONMENT_BUILDER_IMAGE" => Some("builder:dev".into()),
            _ => None,
        });
        assert_eq!(unavailable.status, EnvironmentBuilderStatus::Unavailable);
    }

    #[test]
    fn descriptor_uses_independent_environment_defaults() {
        let descriptor = descriptor_from(|name| match name {
            "FACTORY_ENVIRONMENT_BUILDER_PLATFORM" => Some("aarch64-linux".into()),
            "FACTORY_ENVIRONMENT_BUILDER_POLICY_REVISION" => Some("custom".into()),
            _ => None,
        });
        assert_eq!(descriptor.platform, "aarch64-linux");
        assert_eq!(descriptor.policy_revision, "custom");
        assert_eq!(descriptor.status, EnvironmentBuilderStatus::Unavailable);
    }

    #[test]
    fn absent_schema_version_defaults_to_one() {
        let request = parse_request(r#"{"plan": {}}"#).unwrap();
        assert_eq!(request.schema_version, 1);
    }

    #[test]
    fn fetch_network_distinguishes_absent_from_null() {
        let absent = parse_request("{}").unwrap();
        assert_eq!(absent.fetch_network, None);
        let null = parse_request(r#"{"fetchNetwork": null}"#).unwrap();
        assert_eq!(null.fetch_network, Some(Value::Null));
        let value = parse_request(r#"{"fetchNetwork": "none"}"#).unwrap();
        assert_eq!(value.fetch_network, Some(Value::String("none".into())));
        let number = parse_request(r#"{"fetchNetwork": 5}"#).unwrap();
        assert_eq!(number.fetch_network, Some(serde_json::json!(5)));
    }

    #[test]
    fn license_decisions_accept_only_arrays() {
        let array = parse_request(r#"{"licenseDecisions": [{"id": 1}]}"#).unwrap();
        assert_eq!(array.license_decisions().len(), 1);
        let object = parse_request(r#"{"licenseDecisions": {"id": 1}}"#).unwrap();
        assert!(object.license_decisions().is_empty());
    }

    #[test]
    fn wrong_schema_version_and_non_object_are_rejected() {
        let error = parse_request(r#"{"schemaVersion": 2}"#).unwrap_err();
        assert_eq!(error.code, EnvironmentBlockerCode::EnvironmentSpecInvalid);
        let error = parse_request("[]").unwrap_err();
        assert!(error.message.contains("must be an object"));
        let error = parse_request("not json").unwrap_err();
        assert!(error.message.contains("cannot read the build request"));
    }

    #[test]
    fn run_dir_must_be_absolute_and_is_created() {
        let request = parse_request(r#"{"runDir": "relative"}"#).unwrap();
        assert!(run_dir(&request, None).is_err());

        let directory =
            std::env::temp_dir().join(format!("factory-builder-request-{}", uuid::Uuid::new_v4()));
        let request =
            parse_request(&format!(r#"{{"runDir": "{}"}}"#, directory.display())).unwrap();
        let resolved = run_dir(&request, None).unwrap();
        assert_eq!(resolved, directory);
        assert!(resolved.is_dir());
        let _ = std::fs::remove_dir_all(&resolved);
    }

    #[test]
    fn workspace_defaults_to_the_container_mount() {
        let request = parse_request("{}").unwrap();
        assert_eq!(
            workspace(&request, None).unwrap(),
            PathBuf::from("/inputs/workspace")
        );
        assert!(workspace(&request, Some(Path::new("relative"))).is_err());
    }

    #[test]
    fn version_extraction_uses_the_pinned_patterns() {
        assert_eq!(
            extract_version("nix (Nix) 2.28.3\n", NIX_VERSION_PATTERN),
            Some("2.28.3".into())
        );
        assert_eq!(
            extract_version("devenv 1.11.2\n", DEVENV_VERSION_PATTERN),
            Some("1.11.2".into())
        );
        assert_eq!(extract_version("devenv main", DEVENV_VERSION_PATTERN), None);
    }
}
