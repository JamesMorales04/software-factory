//! Stack-agnostic verification contract.
//!
//! The contract states which verification dimensions are mandatory and where
//! each requirement comes from. It never names a programming language, build
//! system or repository layout; environment command keys are the only inputs.

use std::fmt;

use serde::{Deserialize, Serialize};

pub const VERIFICATION_CONTRACT_SCHEMA_VERSION: u32 = 1;
pub const MAX_REASON_LEN: usize = 500;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VerificationDimension {
    Build,
    Format,
    Lint,
    Typecheck,
    Test,
    Functional,
    Negative,
    Browser,
}

impl VerificationDimension {
    pub const ALL: [Self; 8] = [
        Self::Build,
        Self::Format,
        Self::Lint,
        Self::Typecheck,
        Self::Test,
        Self::Functional,
        Self::Negative,
        Self::Browser,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Build => "build",
            Self::Format => "format",
            Self::Lint => "lint",
            Self::Typecheck => "typecheck",
            Self::Test => "test",
            Self::Functional => "functional",
            Self::Negative => "negative",
            Self::Browser => "browser",
        }
    }

    /// Map to the open check-kind token accepted by the quality gate.
    /// `Typecheck` has no dedicated token and is represented through a
    /// build/lint check at execution time.
    pub fn to_check_kind(self) -> Option<String> {
        match self {
            Self::Build => Some("build".to_string()),
            Self::Format => Some("format".to_string()),
            Self::Lint => Some("lint".to_string()),
            Self::Typecheck => None,
            Self::Test => Some("test".to_string()),
            Self::Functional => Some("functional".to_string()),
            Self::Negative => Some("negative".to_string()),
            Self::Browser => Some("browser".to_string()),
        }
    }

    /// Known dimension mapping hint. Custom check kinds are accepted by Core
    /// and simply have no built-in dimension projection.
    pub fn from_check_kind(kind: &str) -> Option<Self> {
        match kind {
            "build" => Some(Self::Build),
            "format" => Some(Self::Format),
            "lint" => Some(Self::Lint),
            "test" => Some(Self::Test),
            "functional" => Some(Self::Functional),
            "negative" => Some(Self::Negative),
            "browser" => Some(Self::Browser),
            _ => None,
        }
    }
}

impl fmt::Display for VerificationDimension {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.as_str())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VerificationProvenance {
    RepositoryDetected,
    EnvironmentCommand,
    LeadProposed,
    OracleRequired,
}

impl VerificationProvenance {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::RepositoryDetected => "repository_detected",
            Self::EnvironmentCommand => "environment_command",
            Self::LeadProposed => "lead_proposed",
            Self::OracleRequired => "oracle_required",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RequiredDimension {
    pub dimension: VerificationDimension,
    pub provenance: VerificationProvenance,
    pub reason: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct VerificationContract {
    pub schema_version: u32,
    pub required: Vec<RequiredDimension>,
    pub all_findings_block: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VerificationContractError(String);

impl fmt::Display for VerificationContractError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}

impl std::error::Error for VerificationContractError {}

impl VerificationContract {
    /// Build a language-agnostic contract from environment command keys. Known
    /// keys (`build`, `format`, `lint`, `typecheck`, `test`, `run`) become
    /// environment-command requirements. Test, functional and negative
    /// evidence are always mandatory; when no repository tests are detected the
    /// oracle must supply test evidence.
    pub fn from_environment_commands(
        command_keys: &[String],
        repo_has_tests: bool,
        browser: bool,
    ) -> Self {
        let mut required: Vec<RequiredDimension> = Vec::new();
        for key in command_keys {
            let normalized = key.trim().to_ascii_lowercase().replace(['-', '_', ' '], "");
            let dimension = match normalized.as_str() {
                "build" | "compile" => VerificationDimension::Build,
                "format" | "fmt" => VerificationDimension::Format,
                "lint" => VerificationDimension::Lint,
                "typecheck" | "types" => VerificationDimension::Typecheck,
                "test" | "tests" => VerificationDimension::Test,
                "run" | "functional" => VerificationDimension::Functional,
                "negative" => VerificationDimension::Negative,
                "browser" => VerificationDimension::Browser,
                _ => continue,
            };
            push_unique(
                &mut required,
                RequiredDimension {
                    dimension,
                    provenance: VerificationProvenance::EnvironmentCommand,
                    reason: format!("environment command key: {}", key.trim()),
                },
            );
        }
        let has = |required: &[RequiredDimension], dimension: VerificationDimension| {
            required.iter().any(|item| item.dimension == dimension)
        };
        if !has(&required, VerificationDimension::Test) {
            let (provenance, reason) = if repo_has_tests {
                (
                    VerificationProvenance::RepositoryDetected,
                    "repository contains tests; bind a test command",
                )
            } else {
                (
                    VerificationProvenance::OracleRequired,
                    "no repository tests detected; the acceptance oracle must define test evidence",
                )
            };
            push_unique(
                &mut required,
                RequiredDimension {
                    dimension: VerificationDimension::Test,
                    provenance,
                    reason: reason.into(),
                },
            );
        }
        if !has(&required, VerificationDimension::Functional) {
            push_unique(
                &mut required,
                RequiredDimension {
                    dimension: VerificationDimension::Functional,
                    provenance: VerificationProvenance::OracleRequired,
                    reason: "functional acceptance evidence must be defined by an oracle".into(),
                },
            );
        }
        if !has(&required, VerificationDimension::Negative) {
            push_unique(
                &mut required,
                RequiredDimension {
                    dimension: VerificationDimension::Negative,
                    provenance: VerificationProvenance::OracleRequired,
                    reason: "negative acceptance evidence must be defined by an oracle".into(),
                },
            );
        }
        if browser && !has(&required, VerificationDimension::Browser) {
            push_unique(
                &mut required,
                RequiredDimension {
                    dimension: VerificationDimension::Browser,
                    provenance: VerificationProvenance::OracleRequired,
                    reason: "browser acceptance is required for this contract".into(),
                },
            );
        }
        // Stable deterministic ordering by dimension.
        required.sort_by_key(|item| item.dimension);
        Self {
            schema_version: VERIFICATION_CONTRACT_SCHEMA_VERSION,
            required,
            all_findings_block: true,
        }
    }

    pub fn validate(&self) -> Result<(), VerificationContractError> {
        if self.schema_version != VERIFICATION_CONTRACT_SCHEMA_VERSION {
            return Err(VerificationContractError(
                "unsupported verification contract schema version".into(),
            ));
        }
        if self.required.is_empty() || self.required.len() > VerificationDimension::ALL.len() {
            return Err(VerificationContractError(
                "verification contract has an invalid number of requirements".into(),
            ));
        }
        let mut seen = std::collections::BTreeSet::new();
        for item in &self.required {
            if !seen.insert(item.dimension) {
                return Err(VerificationContractError(format!(
                    "duplicate verification dimension: {}",
                    item.dimension
                )));
            }
            let reason = item.reason.trim();
            if reason.is_empty() || item.reason.len() > MAX_REASON_LEN {
                return Err(VerificationContractError(format!(
                    "invalid reason for verification dimension {}",
                    item.dimension
                )));
            }
        }
        for mandatory in [
            VerificationDimension::Test,
            VerificationDimension::Functional,
            VerificationDimension::Negative,
        ] {
            if !seen.contains(&mandatory) {
                return Err(VerificationContractError(format!(
                    "verification contract is missing required dimension {mandatory}"
                )));
            }
        }
        Ok(())
    }
}

fn push_unique(required: &mut Vec<RequiredDimension>, item: RequiredDimension) {
    if !required
        .iter()
        .any(|existing| existing.dimension == item.dimension)
    {
        required.push(item);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn environment_commands_map_language_agnostically() {
        let keys: Vec<String> = ["build", "lint", "format", "typecheck", "test", "run"]
            .iter()
            .map(|key| (*key).to_owned())
            .collect();
        let contract = VerificationContract::from_environment_commands(&keys, true, false);
        contract.validate().unwrap();
        assert!(contract.all_findings_block);
        let dimensions: Vec<_> = contract
            .required
            .iter()
            .map(|item| item.dimension)
            .collect();
        assert_eq!(
            dimensions,
            vec![
                VerificationDimension::Build,
                VerificationDimension::Format,
                VerificationDimension::Lint,
                VerificationDimension::Typecheck,
                VerificationDimension::Test,
                VerificationDimension::Functional,
                VerificationDimension::Negative,
            ]
        );
        for item in &contract.required {
            let expected = if item.dimension == VerificationDimension::Negative {
                VerificationProvenance::OracleRequired
            } else {
                VerificationProvenance::EnvironmentCommand
            };
            assert_eq!(item.provenance, expected);
        }
    }

    #[test]
    fn baseline_dimensions_are_always_present_without_commands() {
        let contract = VerificationContract::from_environment_commands(&[], false, true);
        contract.validate().unwrap();
        let dimensions: Vec<_> = contract
            .required
            .iter()
            .map(|item| item.dimension)
            .collect();
        assert!(dimensions.contains(&VerificationDimension::Test));
        assert!(dimensions.contains(&VerificationDimension::Functional));
        assert!(dimensions.contains(&VerificationDimension::Negative));
        assert!(dimensions.contains(&VerificationDimension::Browser));
        let test = contract
            .required
            .iter()
            .find(|item| item.dimension == VerificationDimension::Test)
            .unwrap();
        assert_eq!(test.provenance, VerificationProvenance::OracleRequired);
    }

    #[test]
    fn repository_tests_are_detected_without_a_command() {
        let contract = VerificationContract::from_environment_commands(&[], true, false);
        contract.validate().unwrap();
        let test = contract
            .required
            .iter()
            .find(|item| item.dimension == VerificationDimension::Test)
            .unwrap();
        assert_eq!(test.provenance, VerificationProvenance::RepositoryDetected);
    }

    #[test]
    fn arbitrary_unknown_stack_is_not_named_or_special_cased() {
        let keys = vec![
            "xylophone-build".to_owned(),
            "quux-test-runner".to_owned(),
            "frobnicator".to_owned(),
        ];
        let contract = VerificationContract::from_environment_commands(&keys, false, false);
        contract.validate().unwrap();
        assert_eq!(contract.required.len(), 3);
        let encoded = serde_json::to_string(&contract).unwrap();
        assert!(!encoded.to_ascii_lowercase().contains("rust"));
        assert!(!encoded.to_ascii_lowercase().contains("python"));
        assert!(!encoded.to_ascii_lowercase().contains("node"));
    }

    #[test]
    fn validation_rejects_duplicates_missing_dimensions_and_unbounded_reasons() {
        let mut contract = VerificationContract::from_environment_commands(&[], true, false);
        contract.required.push(RequiredDimension {
            dimension: VerificationDimension::Test,
            provenance: VerificationProvenance::LeadProposed,
            reason: "duplicate".into(),
        });
        assert!(contract.validate().is_err());

        let mut missing = VerificationContract::from_environment_commands(&[], true, false);
        missing
            .required
            .retain(|item| item.dimension != VerificationDimension::Negative);
        assert!(missing.validate().is_err());

        let mut unbounded = VerificationContract::from_environment_commands(&[], true, false);
        unbounded.required[0].reason = "x".repeat(MAX_REASON_LEN + 1);
        assert!(unbounded.validate().is_err());

        let wrong_version = VerificationContract {
            schema_version: 2,
            ..VerificationContract::from_environment_commands(&[], true, false)
        };
        assert!(wrong_version.validate().is_err());
    }

    #[test]
    fn serde_roundtrip_and_check_kind_mapping_are_stable() {
        let contract = VerificationContract::from_environment_commands(&[], true, false);
        let json = serde_json::to_string(&contract).unwrap();
        let decoded: VerificationContract = serde_json::from_str(&json).unwrap();
        assert_eq!(decoded, contract);
        assert!(json.contains("\"schema_version\":1"));
        assert!(json.contains("\"all_findings_block\":true"));
        assert_eq!(
            VerificationDimension::from_check_kind("functional"),
            Some(VerificationDimension::Functional)
        );
        assert_eq!(VerificationDimension::from_check_kind("custom-kind"), None);
        assert_eq!(VerificationDimension::Typecheck.to_check_kind(), None);
        assert_eq!(
            VerificationDimension::Test.to_check_kind(),
            Some("test".to_string())
        );
    }
}
