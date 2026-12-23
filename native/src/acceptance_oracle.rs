//! Independent acceptance oracle domain.
//!
//! An oracle freezes the acceptance and negative checks that certify a request
//! independently from the implementer/Lead implementation checklist. The
//! frozen oracle digest binds verifier and reviewer receipts to the exact
//! acceptance criteria that were checked.
//!
//! This module is intentionally pure: persistence, independent derivation and
//! verifier/gate integration live in their own slices. Nothing here grants
//! execution, review or merge authority.

use crate::lead::{LeadError, QualityPolicy, SpecCheck};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::BTreeSet;

pub const ACCEPTANCE_ORACLE_SCHEMA_VERSION: u32 = 1;
const MAX_ORACLE_CHECKS: usize = 32;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum OracleSource {
    /// Operator-authored acceptance checks frozen with the Action.
    Owner,
    /// Checks derived from the raw request by an independent oracle role,
    /// without the Lead proposal or candidate implementation.
    IndependentModel,
    /// Checks derived from frozen deterministic conventions/DoD.
    Deterministic,
}

impl OracleSource {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Owner => "OWNER",
            Self::IndependentModel => "INDEPENDENT_MODEL",
            Self::Deterministic => "DETERMINISTIC",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct AcceptanceOracle {
    pub schema_version: u32,
    pub oracle_id: String,
    pub action_id: String,
    pub project_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub campaign_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub request_id: Option<String>,
    pub base_commit: String,
    pub request_sha256: String,
    pub quality_profile: QualityPolicy,
    pub source: OracleSource,
    pub checks: Vec<SpecCheck>,
    pub digest: String,
    pub created_at: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OracleError {
    Shape(String),
    MissingCheckKind(String),
    MissingCheckTag(String),
    TrivialCheck(String),
    DigestMismatch,
}

impl std::fmt::Display for OracleError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Shape(message) => write!(formatter, "acceptance oracle shape: {message}"),
            Self::MissingCheckKind(kind) => {
                write!(formatter, "acceptance oracle is missing a {kind} check")
            }
            Self::MissingCheckTag(tag) => {
                write!(
                    formatter,
                    "acceptance oracle is missing a check tagged {tag}"
                )
            }
            Self::TrivialCheck(check) => {
                write!(formatter, "acceptance oracle check {check:?} is trivial")
            }
            Self::DigestMismatch => write!(formatter, "acceptance oracle digest mismatch"),
        }
    }
}

impl std::error::Error for OracleError {}

impl From<LeadError> for OracleError {
    fn from(error: LeadError) -> Self {
        Self::Shape(error.to_string())
    }
}

impl AcceptanceOracle {
    /// Build and validate a frozen oracle, computing its canonical digest.
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        action_id: &str,
        project_id: &str,
        campaign_id: Option<&str>,
        request_id: Option<&str>,
        base_commit: &str,
        request_sha256: &str,
        quality_profile: QualityPolicy,
        source: OracleSource,
        checks: Vec<SpecCheck>,
        created_at: &str,
    ) -> Result<Self, OracleError> {
        if action_id.trim().is_empty()
            || project_id.trim().is_empty()
            || base_commit.len() != 40
            || !base_commit.bytes().all(|byte| byte.is_ascii_hexdigit())
        {
            return Err(OracleError::Shape(
                "action, project and base commit identity are required".into(),
            ));
        }
        if request_sha256.len() != 64
            || !request_sha256.bytes().all(|byte| byte.is_ascii_hexdigit())
        {
            return Err(OracleError::Shape(
                "request digest must be a 64-character SHA-256".into(),
            ));
        }
        if created_at.trim().is_empty() {
            return Err(OracleError::Shape("created_at is required".into()));
        }
        let mut oracle = Self {
            schema_version: ACCEPTANCE_ORACLE_SCHEMA_VERSION,
            oracle_id: String::new(),
            action_id: action_id.into(),
            project_id: project_id.into(),
            campaign_id: campaign_id.map(str::to_owned),
            request_id: request_id.map(str::to_owned),
            base_commit: base_commit.to_owned(),
            request_sha256: request_sha256.to_owned(),
            quality_profile,
            source,
            checks,
            digest: String::new(),
            created_at: created_at.into(),
        };
        oracle.validate_checks()?;
        oracle.digest = oracle.compute_digest()?;
        oracle.oracle_id = oracle.compute_id()?;
        Ok(oracle)
    }

    pub fn validate(&self) -> Result<(), OracleError> {
        if self.schema_version != ACCEPTANCE_ORACLE_SCHEMA_VERSION {
            return Err(OracleError::Shape(
                "unsupported acceptance oracle schema version".into(),
            ));
        }
        if self.digest.len() != 64
            || !self.digest.bytes().all(|byte| byte.is_ascii_hexdigit())
            || self.digest != self.compute_digest()?
        {
            return Err(OracleError::DigestMismatch);
        }
        let expected_id = self.compute_id()?;
        if self.oracle_id != expected_id {
            return Err(OracleError::Shape(
                "oracle id does not match its frozen identity".into(),
            ));
        }
        self.validate_checks()
    }

    fn validate_checks(&self) -> Result<(), OracleError> {
        if self.checks.is_empty() || self.checks.len() > MAX_ORACLE_CHECKS {
            return Err(OracleError::Shape(
                "an oracle must declare between 1 and 32 checks".into(),
            ));
        }
        self.quality_profile.validate()?;
        crate::lead::validate_mixed_checks(&self.checks)?;
        let present_kinds: BTreeSet<&str> = self
            .checks
            .iter()
            .map(|check| check.kind.as_str())
            .collect();
        for required in &self.quality_profile.required_kinds {
            if !present_kinds.contains(required.as_str()) {
                return Err(OracleError::MissingCheckKind(required.clone()));
            }
        }
        let present_tags: BTreeSet<&str> = self
            .checks
            .iter()
            .flat_map(|check| check.tags.iter().map(String::as_str))
            .collect();
        for required in &self.quality_profile.required_tags {
            if !present_tags.contains(required.as_str()) {
                return Err(OracleError::MissingCheckTag(required.clone()));
            }
        }
        for check in &self.checks {
            if trivial_check_command(&check.command) {
                return Err(OracleError::TrivialCheck(check.id.clone()));
            }
        }
        Ok(())
    }

    /// Canonical digest of the frozen acceptance and negative checks. Verifier
    /// and reviewer receipts bind this exact digest.
    pub fn compute_digest(&self) -> Result<String, OracleError> {
        let encoded = serde_json::to_vec(&self.checks)
            .map_err(|error| OracleError::Shape(error.to_string()))?;
        let mut hasher = Sha256::new();
        hasher.update(b"factory.acceptance-oracle.v1\0");
        hasher.update(encoded);
        Ok(hex(&hasher.finalize()))
    }

    fn compute_id(&self) -> Result<String, OracleError> {
        let digest = self.compute_digest()?;
        let mut hasher = Sha256::new();
        hasher.update(b"factory.acceptance-oracle-id.v1\0");
        hasher.update(self.action_id.as_bytes());
        hasher.update(b"\0");
        hasher.update(self.base_commit.as_bytes());
        hasher.update(b"\0");
        hasher.update(digest.as_bytes());
        Ok(hex(&hasher.finalize())[..32].to_owned())
    }

    /// Check that a receipt-supplied digest matches the frozen oracle.
    pub fn verify_digest(&self, supplied: &str) -> Result<(), OracleError> {
        if self.digest.eq_ignore_ascii_case(supplied) && self.digest == self.compute_digest()? {
            Ok(())
        } else {
            Err(OracleError::DigestMismatch)
        }
    }

    /// Reject any receipt binding if the oracle itself was tampered with.
    pub fn frozen_digest(&self) -> Result<String, OracleError> {
        self.validate()?;
        self.compute_digest()
    }
}

/// Detect acceptance checks that cannot observe candidate behavior. This is a
/// conservative structural floor, not a substitute for independent derivation
/// or review.
pub fn trivial_check_command(command: &[String]) -> bool {
    let Some(executable) = command.first() else {
        return true;
    };
    let executable = executable
        .rsplit('/')
        .next()
        .unwrap_or(executable.as_str())
        .to_ascii_lowercase();
    if matches!(executable.as_str(), "true" | ":" | "echo" | "printf") {
        return true;
    }
    if matches!(executable.as_str(), "sh" | "bash" | "dash")
        && command.get(1).is_some_and(|argument| argument == "-c")
    {
        let script = command
            .get(2)
            .map(|value| value.trim().to_ascii_lowercase())
            .unwrap_or_default();
        if matches!(
            script.as_str(),
            "true" | ":" | "exit 0" | "exit 1" | "false" | "echo ok" | "echo pass"
        ) {
            return true;
        }
    }
    false
}

fn hex(bytes: &[u8]) -> String {
    let mut output = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        use std::fmt::Write as _;
        let _ = write!(output, "{byte:02x}");
    }
    output
}

#[cfg(test)]
mod tests {
    use super::*;

    fn generic_quality() -> QualityPolicy {
        QualityPolicy {
            required_kinds: vec![
                "build".into(),
                "test".into(),
                "functional".into(),
                "negative".into(),
            ],
            required_tags: Vec::new(),
        }
    }

    fn check(id: &str, kind: &str, command: &[&str], expect_exit: i32) -> SpecCheck {
        SpecCheck {
            id: id.into(),
            kind: kind.into(),
            tags: Vec::new(),
            description: format!("{id} check"),
            command: command.iter().map(|value| (*value).to_owned()).collect(),
            expect_exit,
            timeout_secs: 30,
            environment_plan_id: None,
            environment_spec_sha256: None,
        }
    }

    fn generic_checks() -> Vec<SpecCheck> {
        vec![
            check("build", "build", &["cargo", "build"], 0),
            check("test", "test", &["cargo", "test"], 0),
            check(
                "functional",
                "functional",
                &["cargo", "test", "acceptance"],
                0,
            ),
            check(
                "negative",
                "negative",
                &["cargo", "test", "rejects_invalid"],
                1,
            ),
        ]
    }

    fn oracle(checks: Vec<SpecCheck>) -> Result<AcceptanceOracle, OracleError> {
        AcceptanceOracle::new(
            "action-1",
            "project-1",
            Some("campaign-1"),
            Some("request-1"),
            &"a".repeat(40),
            &"b".repeat(64),
            generic_quality(),
            OracleSource::Owner,
            checks,
            "2026-12-21T00:00:00Z",
        )
    }

    #[test]
    fn valid_oracle_binds_all_required_kinds_and_digest() {
        let oracle = oracle(generic_checks()).unwrap();
        assert_eq!(oracle.digest.len(), 64);
        oracle.verify_digest(&oracle.digest).unwrap();
        assert_eq!(oracle.frozen_digest().unwrap(), oracle.digest);
    }

    #[test]
    fn missing_required_kind_is_rejected() {
        let mut checks = generic_checks();
        checks.retain(|check| check.kind != "functional");
        assert_eq!(
            oracle(checks).unwrap_err(),
            OracleError::MissingCheckKind("functional".into())
        );
    }

    #[test]
    fn custom_check_kinds_and_tags_follow_configured_policy() {
        let mut custom = check("smoke", "smoke", &["cargo", "test", "smoke"], 0);
        custom.tags = vec!["security".into()];
        let policy = QualityPolicy {
            required_kinds: vec!["smoke".into()],
            required_tags: vec!["security".into()],
        };
        let checks = vec![
            custom,
            check("negative", "negative", &["cargo", "test", "invalid"], 1),
        ];
        let oracle = AcceptanceOracle::new(
            "action-1",
            "project-1",
            None,
            None,
            &"a".repeat(40),
            &"b".repeat(64),
            policy.clone(),
            OracleSource::Owner,
            checks,
            "2026-12-21T00:00:00Z",
        )
        .unwrap();
        oracle.validate().unwrap();

        let missing_tag = vec![
            check("smoke", "smoke", &["cargo", "test", "smoke"], 0),
            check("negative", "negative", &["cargo", "test", "invalid"], 1),
        ];
        let error = AcceptanceOracle::new(
            "action-1",
            "project-1",
            None,
            None,
            &"a".repeat(40),
            &"b".repeat(64),
            policy,
            OracleSource::Owner,
            missing_tag,
            "2026-12-21T00:00:00Z",
        )
        .unwrap_err();
        assert_eq!(error, OracleError::MissingCheckTag("security".into()));
    }

    #[test]
    fn tautological_commands_are_rejected() {
        for command in [
            vec!["true"],
            vec!["/bin/true"],
            vec!["echo", "ok"],
            vec!["sh", "-c", "true"],
            vec!["bash", "-c", "exit 0"],
        ] {
            assert!(
                trivial_check_command(
                    &command
                        .iter()
                        .map(|value| (*value).to_owned())
                        .collect::<Vec<_>>()
                ),
                "{command:?}"
            );
        }
        assert!(!trivial_check_command(&["cargo".into(), "test".into()]));
    }

    #[test]
    fn negative_check_expecting_zero_is_rejected() {
        let mut checks = generic_checks();
        checks.pop();
        checks.push(check(
            "negative",
            "negative",
            &["cargo", "test", "invalid"],
            0,
        ));
        assert!(matches!(oracle(checks), Err(OracleError::Shape(_))));
    }

    #[test]
    fn tampered_digest_or_checks_are_detected() {
        let mut oracle = oracle(generic_checks()).unwrap();
        assert_eq!(
            oracle.verify_digest(&"c".repeat(64)).unwrap_err(),
            OracleError::DigestMismatch
        );
        oracle.checks[0].command.push("--release".into());
        assert_eq!(
            oracle.verify_digest(&oracle.digest).unwrap_err(),
            OracleError::DigestMismatch
        );
        assert_eq!(
            oracle.frozen_digest().unwrap_err(),
            OracleError::DigestMismatch
        );
    }
}
