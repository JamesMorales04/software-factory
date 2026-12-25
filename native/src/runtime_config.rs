//! Validated runtime configuration: storage retention/pagination/payload
//! bounds, evidence-delta progress defaults and target Nix platforms.
//!
//! Resolution precedence is `env > persisted config > defaults` as required by
//! ADR-0051. Every value is a technical safety ceiling or optional Owner
//! budget, never a productivity cap. `retentionDays = null` means no retention
//! cleanup (unlimited).

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::execution_policy::{ProgressAction, ProgressPolicy};

pub const DEFAULT_OFFICE_PORT: u16 = 8893;
pub const DEFAULT_PLATFORM: &str = "x86_64-linux";
pub const DEFAULT_MAX_PLATFORM_TOKENS: usize = 16;
pub const DEFAULT_PLATFORM_TOKEN_MAX_CHARS: usize = 64;

/// Hard technical safety ceilings. Configured page sizes, payload bounds and
/// retention windows are validated against these; they are not product caps.
pub const STORAGE_PAGE_SIZE_HARD_MAX: usize = 5_000;
pub const STORAGE_PAYLOAD_BYTES_HARD_MAX: usize = 64 * 1024 * 1024;
pub const STORAGE_RETENTION_DAYS_HARD_MAX: u32 = 36_500;
pub const PROGRESS_THRESHOLD_HARD_MAX: u32 = 1_000_000;

pub const DEFAULT_EVENT_PAGE_SIZE: usize = 200;
pub const DEFAULT_PROJECT_TREE_PAGE_SIZE: usize = 500;
pub const DEFAULT_PROJECT_REF_PAGE_SIZE: usize = 200;
pub const DEFAULT_TRACE_EVENT_LIMIT: usize = 200;
pub const DEFAULT_STAGE_TELEMETRY_LIMIT: usize = 500;
pub const DEFAULT_MAX_PAYLOAD_BYTES: usize = 1_048_576;

fn default_event_page_size() -> usize {
    DEFAULT_EVENT_PAGE_SIZE
}
fn default_project_tree_page_size() -> usize {
    DEFAULT_PROJECT_TREE_PAGE_SIZE
}
fn default_project_ref_page_size() -> usize {
    DEFAULT_PROJECT_REF_PAGE_SIZE
}
fn default_trace_event_limit() -> usize {
    DEFAULT_TRACE_EVENT_LIMIT
}
fn default_stage_telemetry_limit() -> usize {
    DEFAULT_STAGE_TELEMETRY_LIMIT
}
fn default_max_payload_bytes() -> usize {
    DEFAULT_MAX_PAYLOAD_BYTES
}

/// Pagination, payload and retention policy. `retention_days = None` is the
/// unlimited default and performs no cleanup.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct StoragePolicy {
    #[serde(default = "default_event_page_size")]
    pub event_page_size: usize,
    #[serde(default = "default_project_tree_page_size")]
    pub project_tree_page_size: usize,
    #[serde(default = "default_project_ref_page_size")]
    pub project_ref_page_size: usize,
    #[serde(default = "default_trace_event_limit")]
    pub trace_event_limit: usize,
    #[serde(default = "default_stage_telemetry_limit")]
    pub stage_telemetry_limit: usize,
    #[serde(default = "default_max_payload_bytes")]
    pub max_payload_bytes: usize,
    /// `None`/`null` means retention is unlimited (no cleanup).
    #[serde(default)]
    pub retention_days: Option<u32>,
}

impl Default for StoragePolicy {
    fn default() -> Self {
        Self {
            event_page_size: DEFAULT_EVENT_PAGE_SIZE,
            project_tree_page_size: DEFAULT_PROJECT_TREE_PAGE_SIZE,
            project_ref_page_size: DEFAULT_PROJECT_REF_PAGE_SIZE,
            trace_event_limit: DEFAULT_TRACE_EVENT_LIMIT,
            stage_telemetry_limit: DEFAULT_STAGE_TELEMETRY_LIMIT,
            max_payload_bytes: DEFAULT_MAX_PAYLOAD_BYTES,
            retention_days: None,
        }
    }
}

impl StoragePolicy {
    pub fn validate(&self) -> Result<(), String> {
        for (name, value) in [
            ("storage.eventPageSize", self.event_page_size),
            ("storage.projectTreePageSize", self.project_tree_page_size),
            ("storage.projectRefPageSize", self.project_ref_page_size),
            ("storage.traceEventLimit", self.trace_event_limit),
            ("storage.stageTelemetryLimit", self.stage_telemetry_limit),
        ] {
            if !(1..=STORAGE_PAGE_SIZE_HARD_MAX).contains(&value) {
                return Err(format!(
                    "{name} must be between 1 and {STORAGE_PAGE_SIZE_HARD_MAX}"
                ));
            }
        }
        if !(256..=STORAGE_PAYLOAD_BYTES_HARD_MAX).contains(&self.max_payload_bytes) {
            return Err(format!(
                "storage.maxPayloadBytes must be between 256 and {STORAGE_PAYLOAD_BYTES_HARD_MAX}"
            ));
        }
        if self
            .retention_days
            .is_some_and(|days| days == 0 || days > STORAGE_RETENTION_DAYS_HARD_MAX)
        {
            return Err(format!(
                "storage.retentionDays must be null or between 1 and {STORAGE_RETENTION_DAYS_HARD_MAX}"
            ));
        }
        Ok(())
    }

    pub fn event_page_size(&self) -> usize {
        self.event_page_size.clamp(1, STORAGE_PAGE_SIZE_HARD_MAX)
    }

    pub fn project_tree_page_size(&self) -> usize {
        self.project_tree_page_size
            .clamp(1, STORAGE_PAGE_SIZE_HARD_MAX)
    }

    pub fn project_ref_page_size(&self) -> usize {
        self.project_ref_page_size
            .clamp(1, STORAGE_PAGE_SIZE_HARD_MAX)
    }

    pub fn trace_event_limit(&self) -> usize {
        self.trace_event_limit.clamp(1, STORAGE_PAGE_SIZE_HARD_MAX)
    }

    pub fn stage_telemetry_limit(&self) -> usize {
        self.stage_telemetry_limit
            .clamp(1, STORAGE_PAGE_SIZE_HARD_MAX)
    }
}

/// Validate a target Nix system token such as `x86_64-linux` or
/// `aarch64-darwin`. This is target environment configuration, not Windows host
/// support.
pub fn validate_platform_token(value: &str) -> Result<(), String> {
    if value.is_empty()
        || value.len() > DEFAULT_PLATFORM_TOKEN_MAX_CHARS
        || value.trim() != value
        || value.chars().any(char::is_control)
        || value.chars().any(char::is_whitespace)
    {
        return Err("platform token must be a bounded non-empty Nix system".into());
    }
    let mut parts = value.split('-');
    let arch = parts.next().unwrap_or_default();
    let os = parts.next().unwrap_or_default();
    if arch.is_empty() || os.is_empty() || parts.next().is_some() {
        return Err("platform token must have <arch>-<os> shape".into());
    }
    if !value.bytes().all(|byte| {
        byte.is_ascii_lowercase() || byte.is_ascii_digit() || matches!(byte, b'_' | b'-')
    }) {
        return Err("platform token contains unsupported characters".into());
    }
    Ok(())
}

pub fn validate_platforms(platforms: &[String]) -> Result<(), String> {
    if platforms.len() > DEFAULT_MAX_PLATFORM_TOKENS {
        return Err(format!(
            "platforms must contain at most {DEFAULT_MAX_PLATFORM_TOKENS} entries"
        ));
    }
    let mut seen = std::collections::BTreeSet::new();
    for platform in platforms {
        validate_platform_token(platform)?;
        if !seen.insert(platform.as_str()) {
            return Err(format!("platforms contains a duplicate: {platform}"));
        }
    }
    Ok(())
}

fn default_platform_string() -> String {
    DEFAULT_PLATFORM.to_owned()
}

fn default_platforms() -> Vec<String> {
    vec![DEFAULT_PLATFORM.to_owned()]
}

/// Target Nix platform configuration for the environment builder.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct EnvironmentBuilderSettings {
    /// Environment-builder image reference. Empty means deployment-selected.
    #[serde(default)]
    pub image: String,
    /// Digest-pinned builder identity (`sha256:<64 hex>`), or empty when the
    /// deployment supplies it from its bundle marker.
    #[serde(default)]
    pub digest: String,
    #[serde(default = "default_platform_string")]
    pub default_platform: String,
    #[serde(default = "default_platforms")]
    pub platforms: Vec<String>,
    #[serde(default)]
    pub default_nixpkgs: String,
}

impl Default for EnvironmentBuilderSettings {
    fn default() -> Self {
        Self {
            image: String::new(),
            digest: String::new(),
            default_platform: default_platform_string(),
            platforms: default_platforms(),
            default_nixpkgs: String::new(),
        }
    }
}

impl EnvironmentBuilderSettings {
    pub fn validate(&self) -> Result<(), String> {
        if self.image.len() > 512
            || self
                .image
                .chars()
                .any(|character| character.is_control() || character.is_whitespace())
        {
            return Err("environmentBuilder.image must be a bounded image reference".into());
        }
        if !self.digest.is_empty() {
            let Some(hex) = self.digest.strip_prefix("sha256:") else {
                return Err("environmentBuilder.digest must be sha256:<64 hex>".into());
            };
            if hex.len() != 64 || !hex.bytes().all(|byte| byte.is_ascii_hexdigit()) {
                return Err("environmentBuilder.digest must be sha256:<64 hex>".into());
            }
        }
        validate_platform_token(&self.default_platform)?;
        validate_platforms(&self.platforms)?;
        if !self.platforms.is_empty() && !self.platforms.contains(&self.default_platform) {
            return Err("environmentBuilder.defaultPlatform must be listed in platforms".into());
        }
        if !self.default_nixpkgs.is_empty() {
            let pin = self.default_nixpkgs.as_str();
            let Some(rest) = pin.strip_prefix("github:NixOS/nixpkgs/") else {
                return Err(
                    "environmentBuilder.defaultNixpkgs must be github:NixOS/nixpkgs/<40-hex-commit>"
                        .into(),
                );
            };
            if rest.len() != 40 || !rest.bytes().all(|byte| byte.is_ascii_hexdigit()) {
                return Err(
                    "environmentBuilder.defaultNixpkgs must pin an exact 40-hex commit".into(),
                );
            }
        }
        Ok(())
    }

    pub fn supports(&self, platform: &str) -> bool {
        platform == self.default_platform || self.platforms.iter().any(|item| item == platform)
    }
}

fn default_office_port() -> u16 {
    DEFAULT_OFFICE_PORT
}

/// Effective runtime configuration.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct RuntimeConfig {
    /// Local Office publication port. Environment (`FACTORY_OFFICE_PORT` /
    /// `FACTORY_PORT`) overrides this configured value.
    #[serde(default = "default_office_port")]
    pub office_port: u16,
    #[serde(default)]
    pub storage: StoragePolicy,
    #[serde(default)]
    pub progress: ProgressPolicy,
    #[serde(default)]
    pub environment_builder: EnvironmentBuilderSettings,
}

impl Default for RuntimeConfig {
    fn default() -> Self {
        Self {
            office_port: DEFAULT_OFFICE_PORT,
            storage: StoragePolicy::default(),
            progress: ProgressPolicy::default(),
            environment_builder: EnvironmentBuilderSettings::default(),
        }
    }
}

impl RuntimeConfig {
    pub fn validate(&self) -> Result<(), String> {
        if self.office_port == 0 {
            return Err("runtime.officePort must be between 1 and 65535".into());
        }
        self.storage.validate()?;
        if self.progress.identical_failure_threshold.get() > PROGRESS_THRESHOLD_HARD_MAX
            || self.progress.no_delta_threshold.get() > PROGRESS_THRESHOLD_HARD_MAX
        {
            return Err(format!(
                "progress thresholds must be at most {PROGRESS_THRESHOLD_HARD_MAX}"
            ));
        }
        self.progress
            .autonomy
            .validate()
            .map_err(|reason| format!("progress.autonomy: {reason}"))?;
        self.environment_builder.validate()?;
        Ok(())
    }

    /// Resolve persisted JSON and environment overrides. Empty/absent values
    /// use defaults. Environment variables always win over persisted config.
    pub fn resolve(
        stored: Option<&str>,
        env: &impl Fn(&str) -> Option<String>,
    ) -> Result<Self, String> {
        Self::resolve_with_config(stored, None, env)
    }

    /// Layered resolution `env > config-file > stored > defaults`. The
    /// validated portable-config runtime section is the configured layer.
    pub fn resolve_with_config(
        stored: Option<&str>,
        configured: Option<&RuntimeConfig>,
        env: &impl Fn(&str) -> Option<String>,
    ) -> Result<Self, String> {
        let mut config = match configured {
            Some(configured) => configured.clone(),
            None => match stored.map(str::trim).filter(|value| !value.is_empty()) {
                Some(raw) => serde_json::from_str::<RuntimeConfig>(raw)
                    .map_err(|error| format!("stored runtime config is invalid: {error}"))?,
                None => Self::default(),
            },
        };
        config.validate()?;

        let env_usize = |name: &str, target: &mut usize| -> Result<(), String> {
            if let Some(raw) = env(name).filter(|value| !value.trim().is_empty()) {
                *target = raw
                    .trim()
                    .parse::<usize>()
                    .map_err(|_| format!("{name} must be a positive integer"))?;
            }
            Ok(())
        };
        env_usize(
            "FACTORY_STORAGE_EVENT_PAGE_SIZE",
            &mut config.storage.event_page_size,
        )?;
        env_usize(
            "FACTORY_STORAGE_PROJECT_TREE_PAGE_SIZE",
            &mut config.storage.project_tree_page_size,
        )?;
        env_usize(
            "FACTORY_STORAGE_PROJECT_REF_PAGE_SIZE",
            &mut config.storage.project_ref_page_size,
        )?;
        env_usize(
            "FACTORY_STORAGE_TRACE_EVENT_LIMIT",
            &mut config.storage.trace_event_limit,
        )?;
        env_usize(
            "FACTORY_STORAGE_STAGE_TELEMETRY_LIMIT",
            &mut config.storage.stage_telemetry_limit,
        )?;
        env_usize(
            "FACTORY_STORAGE_MAX_PAYLOAD_BYTES",
            &mut config.storage.max_payload_bytes,
        )?;
        if let Some(raw) =
            env("FACTORY_STORAGE_RETENTION_DAYS").filter(|value| !value.trim().is_empty())
        {
            let trimmed = raw.trim();
            config.storage.retention_days = if trimmed.eq_ignore_ascii_case("null")
                || trimmed.eq_ignore_ascii_case("unlimited")
            {
                None
            } else {
                Some(trimmed.parse::<u32>().map_err(|_| {
                    "FACTORY_STORAGE_RETENTION_DAYS must be null or an integer".to_string()
                })?)
            };
        }
        if let Some(raw) = env("FACTORY_OFFICE_PORT")
            .or_else(|| env("FACTORY_PORT"))
            .filter(|value| !value.trim().is_empty())
        {
            config.office_port = raw
                .trim()
                .parse::<u16>()
                .ok()
                .filter(|port| *port > 0)
                .ok_or_else(|| "FACTORY_OFFICE_PORT must be a port in 1..=65535".to_string())?;
        }
        if let Some(raw) = env("FACTORY_PROGRESS_ENABLED").filter(|value| !value.trim().is_empty())
        {
            config.progress.enabled = parse_bool("FACTORY_PROGRESS_ENABLED", &raw)?;
        }
        for (name, target) in [
            (
                "FACTORY_PROGRESS_IDENTICAL_FAILURE_THRESHOLD",
                &mut config.progress.identical_failure_threshold,
            ),
            (
                "FACTORY_PROGRESS_NO_DELTA_THRESHOLD",
                &mut config.progress.no_delta_threshold,
            ),
        ] {
            if let Some(raw) = env(name).filter(|value| !value.trim().is_empty()) {
                let value = raw
                    .trim()
                    .parse::<u32>()
                    .map_err(|_| format!("{name} must be a positive integer"))?;
                *target = std::num::NonZeroU32::new(value)
                    .ok_or_else(|| format!("{name} must be positive"))?;
            }
        }
        if let Some(raw) = env("FACTORY_PROGRESS_ACTION").filter(|value| !value.trim().is_empty()) {
            config.progress.action = ProgressAction::parse(&raw.trim().to_ascii_uppercase())
                .ok_or_else(|| {
                    "FACTORY_PROGRESS_ACTION must be DIAGNOSE, ESCALATE or PAUSE".to_string()
                })?;
        }
        if let Some(raw) =
            env("FACTORY_ENVIRONMENT_BUILDER_IMAGE").filter(|value| !value.trim().is_empty())
        {
            config.environment_builder.image = raw.trim().to_owned();
        }
        if let Some(raw) =
            env("FACTORY_ENVIRONMENT_BUILDER_DIGEST").filter(|value| !value.trim().is_empty())
        {
            config.environment_builder.digest = raw.trim().to_owned();
        }
        if let Some(raw) = env("FACTORY_ENVIRONMENT_BUILDER_DEFAULT_PLATFORM")
            .or_else(|| env("FACTORY_ENVIRONMENT_BUILDER_PLATFORM"))
            .filter(|value| !value.trim().is_empty())
        {
            config.environment_builder.default_platform = raw.trim().to_owned();
        }
        if let Some(raw) =
            env("FACTORY_ENVIRONMENT_BUILDER_PLATFORMS").filter(|value| !value.trim().is_empty())
        {
            config.environment_builder.platforms = raw
                .split(',')
                .map(|value| value.trim().to_owned())
                .filter(|value| !value.is_empty())
                .collect();
        }
        let platform_env_set = env("FACTORY_ENVIRONMENT_BUILDER_DEFAULT_PLATFORM").is_some()
            || env("FACTORY_ENVIRONMENT_BUILDER_PLATFORM").is_some();
        if platform_env_set
            && !config
                .environment_builder
                .platforms
                .contains(&config.environment_builder.default_platform)
        {
            config
                .environment_builder
                .platforms
                .push(config.environment_builder.default_platform.clone());
        }
        if let Some(raw) =
            env("FACTORY_ENVIRONMENT_DEFAULT_NIXPKGS").filter(|value| !value.trim().is_empty())
        {
            config.environment_builder.default_nixpkgs = raw.trim().to_owned();
        }
        config.validate()?;
        Ok(config)
    }

    pub fn resolve_default() -> Result<Self, String> {
        Self::resolve(None, &|name| std::env::var(name).ok())
    }
}

fn parse_bool(name: &str, value: &str) -> Result<bool, String> {
    match value.trim().to_ascii_lowercase().as_str() {
        "1" | "true" | "yes" | "on" => Ok(true),
        "0" | "false" | "no" | "off" => Ok(false),
        _ => Err(format!("{name} must be a boolean")),
    }
}

fn sha256_hex(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    digest.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// Deterministically truncate an over-long plain-text payload, retaining its
/// SHA-256 and original length. The result never exceeds `max_bytes` (which
/// must be at least 256 bytes).
pub fn bound_text_payload(value: &str, max_bytes: usize) -> String {
    let max_bytes = max_bytes.max(256);
    if value.len() <= max_bytes {
        return value.to_owned();
    }
    let hash = sha256_hex(value.as_bytes());
    let suffix = format!(
        "\n[truncated sha256={} originalBytes={}]",
        hash,
        value.len()
    );
    let allowance = max_bytes.saturating_sub(suffix.len());
    let mut end = allowance.min(value.len());
    while end > 0 && !value.is_char_boundary(end) {
        end -= 1;
    }
    let mut out = String::with_capacity(end + suffix.len());
    out.push_str(&value[..end]);
    out.push_str(&suffix);
    out
}

/// Deterministically bound a JSON payload while preserving valid JSON. An
/// oversized value becomes a bounded summary with its original byte length and
/// SHA-256.
pub fn bound_json_payload(value: &serde_json::Value, max_bytes: usize) -> String {
    let max_bytes = max_bytes.max(256);
    let raw = serde_json::to_string(value).unwrap_or_else(|_| "null".to_owned());
    if raw.len() <= max_bytes {
        return raw;
    }
    let hash = sha256_hex(raw.as_bytes());
    let mut preview_chars = raw.chars().count().min(max_bytes.saturating_sub(160) / 2);
    loop {
        let summary = serde_json::json!({
            "truncated": true,
            "originalBytes": raw.len(),
            "sha256": hash,
            "preview": raw.chars().take(preview_chars).collect::<String>(),
        });
        let encoded = serde_json::to_string(&summary).unwrap_or_else(|_| "{}".to_owned());
        if encoded.len() <= max_bytes || preview_chars == 0 {
            if encoded.len() <= max_bytes {
                return encoded;
            }
            return serde_json::json!({
                "truncated": true,
                "originalBytes": raw.len(),
                "sha256": hash,
            })
            .to_string();
        }
        preview_chars /= 2;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    fn env(pairs: &[(&str, &str)]) -> impl Fn(&str) -> Option<String> {
        let map: BTreeMap<String, String> = pairs
            .iter()
            .map(|(key, value)| ((*key).to_owned(), (*value).to_owned()))
            .collect();
        move |name| map.get(name).cloned()
    }

    #[test]
    fn defaults_are_unlimited_retention_and_valid() {
        let config = RuntimeConfig::default();
        config.validate().unwrap();
        assert_eq!(config.storage.retention_days, None);
        assert_eq!(config.storage.event_page_size, 200);
        assert_eq!(config.environment_builder.default_platform, "x86_64-linux");
        assert!(config.progress.enabled);
    }

    #[test]
    fn env_overrides_persisted_config_and_validation_bounds_apply() {
        let stored = r#"{
          "storage": {"eventPageSize": 50, "maxPayloadBytes": 2048, "retentionDays": 30},
          "progress": {"enabled": true, "identicalFailureThreshold": 5, "noDeltaThreshold": 6, "action": "ESCALATE"},
          "environmentBuilder": {"defaultPlatform": "x86_64-linux", "platforms": ["x86_64-linux", "aarch64-linux"]}
        }"#;
        let config = RuntimeConfig::resolve(
            Some(stored),
            &env(&[
                ("FACTORY_STORAGE_EVENT_PAGE_SIZE", "75"),
                ("FACTORY_STORAGE_RETENTION_DAYS", "null"),
                ("FACTORY_PROGRESS_ACTION", "pause"),
                (
                    "FACTORY_ENVIRONMENT_BUILDER_DEFAULT_PLATFORM",
                    "aarch64-linux",
                ),
            ]),
        )
        .unwrap();
        assert_eq!(config.storage.event_page_size, 75);
        assert_eq!(config.storage.retention_days, None);
        assert_eq!(config.progress.action, ProgressAction::Pause);
        assert_eq!(config.progress.no_delta_threshold.get(), 6);
        assert_eq!(config.environment_builder.default_platform, "aarch64-linux");

        let invalid = RuntimeConfig::resolve(
            Some(stored),
            &env(&[
                ("FACTORY_STORAGE_PAGE_SIZE_HARD", "1"),
                ("FACTORY_STORAGE_EVENT_PAGE_SIZE", "999999"),
            ]),
        );
        assert!(invalid.is_err());

        let bad_platform = RuntimeConfig::resolve(
            Some(
                r#"{"environmentBuilder":{"defaultPlatform":"x86_64-linux","platforms":["X86_64-Linux"]}}"#,
            ),
            &env(&[]),
        );
        assert!(bad_platform.is_err());
        assert!(validate_platform_token("aarch64-darwin").is_ok());
        assert!(validate_platform_token("x86_64-windows").is_ok());
        assert!(validate_platform_token("linux").is_err());
        assert!(validate_platform_token("x86_64-linux-extra").is_err());
    }

    #[test]
    fn env_default_platform_in_platforms_is_not_duplicated() {
        // Compose sets FACTORY_ENVIRONMENT_BUILDER_PLATFORM=x86_64-linux while
        // the default platforms list already contains it. The override must not
        // append the same token again (which fails validation and blocks every
        // runtime/project operation).
        let config = RuntimeConfig::resolve(
            None,
            &env(&[("FACTORY_ENVIRONMENT_BUILDER_PLATFORM", "x86_64-linux")]),
        )
        .unwrap();
        assert_eq!(config.environment_builder.default_platform, "x86_64-linux");
        assert_eq!(config.environment_builder.platforms, vec!["x86_64-linux"]);

        let added = RuntimeConfig::resolve(
            None,
            &env(&[("FACTORY_ENVIRONMENT_BUILDER_PLATFORM", "aarch64-linux")]),
        )
        .unwrap();
        assert_eq!(
            added.environment_builder.platforms,
            vec!["x86_64-linux", "aarch64-linux"]
        );
    }

    #[test]
    fn layered_resolution_is_env_over_configured_file_over_stored_then_defaults() {
        let stored = r#"{"storage":{"eventPageSize":20}}"#;
        let mut configured = RuntimeConfig::default();
        configured.storage.event_page_size = 40;
        configured.storage.retention_days = Some(30);
        configured.office_port = 9000;
        configured.environment_builder.image = "localhost/configured:1".into();
        let resolved = RuntimeConfig::resolve_with_config(
            Some(stored),
            Some(&configured),
            &env(&[
                ("FACTORY_STORAGE_EVENT_PAGE_SIZE", "75"),
                ("FACTORY_OFFICE_PORT", "9100"),
                ("FACTORY_STORAGE_RETENTION_DAYS", "null"),
            ]),
        )
        .unwrap();
        assert_eq!(resolved.storage.event_page_size, 75);
        assert_eq!(resolved.storage.retention_days, None);
        assert_eq!(resolved.office_port, 9100);
        assert_eq!(resolved.environment_builder.image, "localhost/configured:1");
        // Without the env layer, configured wins over stored.
        let configured_only =
            RuntimeConfig::resolve_with_config(Some(stored), Some(&configured), &env(&[])).unwrap();
        assert_eq!(configured_only.storage.event_page_size, 40);
        assert_eq!(configured_only.office_port, 9000);
        assert_eq!(configured_only.storage.retention_days, Some(30));
    }

    #[test]
    fn payload_bounds_are_deterministic_and_preserve_hashes() {
        let raw = "a".repeat(10_000);
        let bound = bound_text_payload(&raw, 512);
        assert!(bound.len() <= 512);
        assert!(bound.contains("truncated sha256="));
        assert_eq!(bound, bound_text_payload(&raw, 512));

        let json = serde_json::json!({"log": "x".repeat(10_000), "status": "ok"});
        let bounded = bound_json_payload(&json, 512);
        assert!(bounded.len() <= 512);
        let parsed: serde_json::Value = serde_json::from_str(&bounded).unwrap();
        assert_eq!(parsed["truncated"], true);
        assert!(parsed["sha256"].as_str().unwrap().len() == 64);

        let small = serde_json::json!({"ok": true});
        assert_eq!(bound_json_payload(&small, 512), small.to_string());
    }
}
