//! Trusted reviewer identity configuration.
//!
//! Compose provisions one canonical reviewer token and principal. Reviewer
//! specializations are Core-issued sessions/principals, not process roles. Core
//! authenticates the process token and derives the principal from this trusted
//! configuration; a receipt can never choose its own identity. Tokens are held
//! only in memory and are registered with telemetry redaction by the caller.

use std::collections::{BTreeMap, BTreeSet};

use serde::Deserialize;

use crate::planning::{ReviewerPlan, ReviewerRole};
use crate::review_roles::{ReviewerIdentityAssignment, identity_assignments};
use crate::secure_compare::constant_time_eq;

const MAX_IDENTITIES: usize = 16;
const MIN_TOKEN_BYTES: usize = 32;
const MAX_CONFIG_BYTES: u64 = 64 * 1024;

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct ReviewerIdentityConfig {
    principal_id: String,
    #[serde(default)]
    role: Option<ReviewerRole>,
    token_file: String,
}

#[derive(Clone)]
pub struct ReviewerIdentity {
    principal_id: String,
    role: Option<ReviewerRole>,
    token: String,
}

impl ReviewerIdentity {
    pub fn principal_id(&self) -> &str {
        &self.principal_id
    }

    pub fn role(&self) -> Option<ReviewerRole> {
        self.role
    }
}

#[derive(Clone)]
pub struct ReviewerIdentitySet {
    identities: Vec<ReviewerIdentity>,
}

impl ReviewerIdentitySet {
    /// Load trusted identities from `FACTORY_REVIEWER_IDENTITIES_JSON` or
    /// `FACTORY_REVIEWER_IDENTITIES_FILE`, or from the single canonical process
    /// credential when neither variable is configured.
    pub fn from_env() -> Result<Self, String> {
        let raw = std::env::var("FACTORY_REVIEWER_IDENTITIES_JSON").ok();
        let file = std::env::var("FACTORY_REVIEWER_IDENTITIES_FILE").ok();
        match (raw, file) {
            (Some(_), Some(_)) => Err(
                "FACTORY_REVIEWER_IDENTITIES_JSON and FACTORY_REVIEWER_IDENTITIES_FILE must not both be set"
                    .into(),
            ),
            (Some(raw), None) => Self::from_json(&raw),
            (None, Some(path)) => Self::from_config_file(&path),
            (None, None) => Self::legacy_single_identity(),
        }
    }

    pub fn from_config_file(path: &str) -> Result<Self, String> {
        let path = std::path::Path::new(path);
        if !path.is_absolute() || !path.is_file() {
            return Err("FACTORY_REVIEWER_IDENTITIES_FILE must be an absolute regular file".into());
        }
        let metadata = std::fs::metadata(path)
            .map_err(|error| format!("cannot inspect reviewer identities file: {error}"))?;
        if metadata.len() == 0 || metadata.len() > MAX_CONFIG_BYTES {
            return Err("reviewer identities file is empty or exceeds its bound".into());
        }
        let raw = std::fs::read_to_string(path)
            .map_err(|error| format!("cannot read reviewer identities file: {error}"))?;
        Self::from_json(&raw)
    }

    pub fn from_json(raw: &str) -> Result<Self, String> {
        let configs: Vec<ReviewerIdentityConfig> = serde_json::from_str(raw)
            .map_err(|_| "reviewer identities configuration is invalid JSON".to_string())?;
        if configs.is_empty() || configs.len() > MAX_IDENTITIES {
            return Err("reviewer identities configuration is empty or exceeds its bound".into());
        }
        let mut material = Vec::with_capacity(configs.len());
        for config in configs {
            let token = crate::secrets::read_restricted_file(
                "FACTORY_REVIEWER_IDENTITY_TOKEN",
                &config.token_file,
            )?;
            material.push((config.principal_id, config.role, token));
        }
        Self::from_entries(material)
    }

    /// Validated constructor shared by configuration loading and tests.
    pub fn from_material(material: Vec<(String, ReviewerRole, String)>) -> Result<Self, String> {
        Self::from_entries(
            material
                .into_iter()
                .map(|(principal, role, token)| (principal, Some(role), token))
                .collect(),
        )
    }

    fn from_entries(material: Vec<(String, Option<ReviewerRole>, String)>) -> Result<Self, String> {
        if material.is_empty() || material.len() > MAX_IDENTITIES {
            return Err("reviewer identities configuration is empty or exceeds its bound".into());
        }
        let mut principals = BTreeSet::new();
        let mut roles = BTreeSet::new();
        let mut tokens = BTreeSet::new();
        let mut identities = Vec::with_capacity(material.len());
        for (principal_id, role, token) in material {
            if principal_id.trim().is_empty()
                || principal_id.len() > 128
                || principal_id.chars().any(|character| character.is_control())
            {
                return Err("reviewer principal identity is invalid".into());
            }
            if !principals.insert(principal_id.clone()) {
                return Err("reviewer principals must be unique".into());
            }
            if let Some(role) = role
                && !roles.insert(role)
            {
                return Err("each reviewer specialization must have at most one identity".into());
            }
            if token.len() < MIN_TOKEN_BYTES {
                return Err("reviewer identity token is too short".into());
            }
            if !tokens.insert(token.clone()) {
                return Err("reviewer tokens must be unique per identity".into());
            }
            identities.push(ReviewerIdentity {
                principal_id,
                role,
                token,
            });
        }
        Ok(Self { identities })
    }

    fn legacy_single_identity() -> Result<Self, String> {
        let token = crate::secrets::required("FACTORY_REVIEWER_TOKEN")?;
        if token.len() < MIN_TOKEN_BYTES {
            return Err("FACTORY_REVIEWER_TOKEN must be at least 32 bytes".into());
        }
        let principal = std::env::var("FACTORY_REVIEWER_PRINCIPAL")
            .unwrap_or_else(|_| "reviewer-process".into());
        if principal.trim().is_empty() || principal.len() > 128 {
            return Err("FACTORY_REVIEWER_PRINCIPAL is invalid".into());
        }
        Ok(Self {
            identities: vec![ReviewerIdentity {
                principal_id: principal,
                role: None,
                token,
            }],
        })
    }

    pub fn authenticate(&self, token: &str) -> Option<&ReviewerIdentity> {
        self.identities
            .iter()
            .find(|identity| constant_time_eq(identity.token.as_bytes(), token.as_bytes()))
    }

    pub fn tokens(&self) -> impl Iterator<Item = &str> {
        self.identities
            .iter()
            .map(|identity| identity.token.as_str())
    }

    pub fn principals(&self) -> impl Iterator<Item = &str> {
        self.identities
            .iter()
            .map(|identity| identity.principal_id.as_str())
    }

    pub fn role_principals(&self) -> BTreeMap<ReviewerRole, String> {
        self.identities
            .iter()
            .filter_map(|identity| {
                identity
                    .role
                    .map(|role| (role, identity.principal_id.clone()))
            })
            .collect()
    }

    /// Fail closed unless the deployment has at least one authenticated
    /// reviewer identity and the plan itself is valid. Independence is bound
    /// to Core sessions/principals and receipts per specialization, not to
    /// provider/model or a process per specialization.
    pub fn validate_plan(&self, plan: &ReviewerPlan) -> Result<(), String> {
        plan.validate()?;
        if self.identities.is_empty() {
            return Err("reviewer independence requires an authenticated reviewer identity".into());
        }
        Ok(())
    }

    pub fn assignments_for_plan(
        &self,
        plan: &ReviewerPlan,
        provider: &str,
        model: &str,
    ) -> Result<Vec<ReviewerIdentityAssignment>, String> {
        self.assignments_for_plan_with_mode(
            plan,
            crate::execution_profile::ReviewMode::Independent,
            provider,
            model,
        )
    }

    /// Compile one frozen assignment per required specialization. INDEPENDENT
    /// mode requires a distinct principal per role. COMBINED mode uses one
    /// reviewer process/principal for a single combined session and receipt,
    /// so every required role is bound to that same principal.
    pub fn assignments_for_plan_with_mode(
        &self,
        plan: &ReviewerPlan,
        mode: crate::execution_profile::ReviewMode,
        provider: &str,
        model: &str,
    ) -> Result<Vec<ReviewerIdentityAssignment>, String> {
        self.validate_plan(plan)?;
        let base = self
            .identities
            .first()
            .map(|identity| identity.principal_id.clone())
            .ok_or_else(|| "reviewer identity is missing".to_string())?;
        let principal = self
            .identities
            .iter()
            .find(|identity| identity.role.is_none())
            .map(|identity| identity.principal_id.clone())
            .unwrap_or(base);
        if mode == crate::execution_profile::ReviewMode::Combined {
            return Ok(plan
                .required
                .iter()
                .map(|role| ReviewerIdentityAssignment {
                    role: *role,
                    principal_id: principal.clone(),
                    provider: provider.to_owned(),
                    model: model.to_owned(),
                })
                .collect());
        }
        let mut principals = self.role_principals();
        for role in &plan.required {
            principals.entry(*role).or_insert_with(|| {
                format!("{principal}:{}", crate::review_roles::role_slug(*role))
            });
        }
        identity_assignments(plan, provider, model, &principals)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use std::os::unix::fs::PermissionsExt;

    fn token_file(value: &str) -> std::path::PathBuf {
        let path = std::env::temp_dir().join(format!(
            "factory-reviewer-token-{}-{}.txt",
            std::process::id(),
            uuid::Uuid::new_v4()
        ));
        let mut file = std::fs::File::create(&path).unwrap();
        file.write_all(value.as_bytes()).unwrap();
        drop(file);
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600)).unwrap();
        path
    }

    fn config_entry(token: &std::path::Path, principal: &str, role: &str) -> String {
        format!(
            r#"{{"principalId":"{principal}","role":"{role}","tokenFile":"{}"}}"#,
            token.display()
        )
    }

    #[test]
    fn parses_unique_identities_and_authenticates_each_token() {
        let functional = token_file("functional-token-aaaaaaaaaaaaaaaaaaaa");
        let security = token_file("security-token-bbbbbbbbbbbbbbbbbbbbbb");
        let raw = format!(
            "[{},{}]",
            config_entry(&functional, "reviewer-specialty-functional", "FUNCTIONAL"),
            config_entry(&security, "reviewer-specialty-security", "SECURITY")
        );
        let set = ReviewerIdentitySet::from_json(&raw).unwrap();
        assert_eq!(set.principals().count(), 2);
        assert_eq!(
            set.authenticate("security-token-bbbbbbbbbbbbbbbbbbbbbb")
                .unwrap()
                .role(),
            Some(ReviewerRole::Security)
        );
        assert!(set.authenticate("unknown").is_none());
        let _ = std::fs::remove_file(functional);
        let _ = std::fs::remove_file(security);
    }

    #[test]
    fn duplicate_tokens_principals_and_roles_are_rejected() {
        let first = token_file("shared-token-aaaaaaaaaaaaaaaaaaaaaa");
        let second = token_file("shared-token-aaaaaaaaaaaaaaaaaaaaaa");
        let duplicate_token = format!(
            "[{},{}]",
            config_entry(&first, "reviewer-specialty-functional", "FUNCTIONAL"),
            config_entry(&second, "reviewer-specialty-security", "SECURITY")
        );
        assert!(ReviewerIdentitySet::from_json(&duplicate_token).is_err());
        let other = token_file("other-token-ccccccccccccccccccccccc");
        let duplicate_principal = format!(
            "[{},{}]",
            config_entry(&first, "reviewer-same", "FUNCTIONAL"),
            config_entry(&other, "reviewer-same", "SECURITY")
        );
        assert!(ReviewerIdentitySet::from_json(&duplicate_principal).is_err());
        let _ = std::fs::remove_file(first);
        let _ = std::fs::remove_file(second);
        let _ = std::fs::remove_file(other);
    }

    #[test]
    fn single_reviewer_identity_covers_the_plan_with_core_sessions() {
        let reviewer = token_file("reviewer-token-aaaaaaaaaaaaaaaaaaaaaa");
        let raw = format!(
            r#"[{{"principalId":"reviewer-process","tokenFile":"{}"}}]"#,
            reviewer.display()
        );
        let set = ReviewerIdentitySet::from_json(&raw).unwrap();
        let plan = ReviewerPlan::for_lane(crate::planning::PlanningLane::FormalSpec, false);
        set.validate_plan(&plan).unwrap();
        let assignments = set
            .assignments_for_plan(&plan, "codex", "gpt-6-luna")
            .unwrap();
        assert_eq!(assignments.len(), plan.required.len());
        let principals = assignments
            .iter()
            .map(|assignment| assignment.principal_id.as_str())
            .collect::<std::collections::BTreeSet<_>>();
        assert_eq!(principals.len(), assignments.len());
        let _ = std::fs::remove_file(reviewer);
    }
}
