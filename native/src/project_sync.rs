//! Project synchronization classification and durable state contract.
//!
//! Synchronization state is descriptive; it never authorizes a merge, push or
//! delivery. Classification is deterministic from ancestor facts supplied by
//! the Git adapter.

use std::fmt;

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum ProjectSyncState {
    UpToDate,
    Behind,
    Diverged,
    LocalOnly,
    FetchError,
    Unknown,
}

impl ProjectSyncState {
    pub const ALL: [Self; 6] = [
        Self::UpToDate,
        Self::Behind,
        Self::Diverged,
        Self::LocalOnly,
        Self::FetchError,
        Self::Unknown,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::UpToDate => "UP_TO_DATE",
            Self::Behind => "BEHIND",
            Self::Diverged => "DIVERGED",
            Self::LocalOnly => "LOCAL_ONLY",
            Self::FetchError => "FETCH_ERROR",
            Self::Unknown => "UNKNOWN",
        }
    }

    pub fn parse(value: &str) -> Result<Self, ProjectSyncError> {
        match value {
            "UP_TO_DATE" => Ok(Self::UpToDate),
            "BEHIND" => Ok(Self::Behind),
            "DIVERGED" => Ok(Self::Diverged),
            "LOCAL_ONLY" => Ok(Self::LocalOnly),
            "FETCH_ERROR" => Ok(Self::FetchError),
            "UNKNOWN" => Ok(Self::Unknown),
            _ => Err(ProjectSyncError("unknown project sync state".into())),
        }
    }
}

impl fmt::Display for ProjectSyncState {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.as_str())
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProjectSyncError(String);

impl fmt::Display for ProjectSyncError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}

impl std::error::Error for ProjectSyncError {}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProjectSyncStatus {
    pub project_id: String,
    pub remote_url: String,
    pub branch: String,
    pub local_base_commit: String,
    #[serde(default)]
    pub remote_commit: Option<String>,
    pub state: ProjectSyncState,
    #[serde(default)]
    pub last_fetched_at: Option<String>,
    #[serde(default)]
    pub last_error: Option<String>,
}

fn valid_commit(value: &str) -> bool {
    (value.len() == 40 || value.len() == 64)
        && value
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
}

impl ProjectSyncStatus {
    pub fn validate(&self) -> Result<(), ProjectSyncError> {
        if self.project_id.is_empty()
            || self.project_id.len() > 200
            || self.project_id.trim() != self.project_id
            || self.project_id.chars().any(char::is_control)
        {
            return Err(ProjectSyncError("invalid sync project_id".into()));
        }
        if self.remote_url.len() > 2_048
            || self.remote_url.chars().any(char::is_control)
            || self.remote_url.trim() != self.remote_url
        {
            return Err(ProjectSyncError("invalid sync remote_url".into()));
        }
        if self.branch.is_empty()
            || self.branch.len() > 255
            || self.branch.trim() != self.branch
            || self.branch.chars().any(char::is_control)
        {
            return Err(ProjectSyncError("invalid sync branch".into()));
        }
        if !valid_commit(&self.local_base_commit) {
            return Err(ProjectSyncError("invalid sync local_base_commit".into()));
        }
        if let Some(remote_commit) = &self.remote_commit
            && !valid_commit(remote_commit)
        {
            return Err(ProjectSyncError("invalid sync remote_commit".into()));
        }
        if let Some(last_fetched_at) = &self.last_fetched_at
            && (last_fetched_at.is_empty()
                || last_fetched_at.len() > 64
                || last_fetched_at.chars().any(char::is_control))
        {
            return Err(ProjectSyncError("invalid sync last_fetched_at".into()));
        }
        if let Some(last_error) = &self.last_error
            && (last_error.len() > 2_000 || last_error.chars().any(|value| value == '\0'))
        {
            return Err(ProjectSyncError("invalid sync last_error".into()));
        }
        if self.state == ProjectSyncState::FetchError
            && self
                .last_error
                .as_deref()
                .is_none_or(|error| error.trim().is_empty())
        {
            return Err(ProjectSyncError(
                "FETCH_ERROR requires a non-empty last_error".into(),
            ));
        }
        Ok(())
    }
}

/// Classify synchronization from deterministic Git ancestry facts.
///
/// `is_ancestor` is true when `local_base` is an ancestor of (or equal to)
/// `remote_commit`. `local_advanced` is true when the local branch carries
/// commits beyond `local_base`.
pub fn classify_sync(
    local_base: &str,
    remote_commit: Option<&str>,
    is_ancestor: bool,
    local_advanced: bool,
) -> ProjectSyncState {
    let Some(remote_commit) = remote_commit else {
        return if local_advanced {
            ProjectSyncState::LocalOnly
        } else {
            ProjectSyncState::Unknown
        };
    };
    if local_base.eq_ignore_ascii_case(remote_commit) {
        return if local_advanced {
            ProjectSyncState::LocalOnly
        } else {
            ProjectSyncState::UpToDate
        };
    }
    if is_ancestor {
        if local_advanced {
            ProjectSyncState::Diverged
        } else {
            ProjectSyncState::Behind
        }
    } else {
        ProjectSyncState::Diverged
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn status(state: ProjectSyncState) -> ProjectSyncStatus {
        ProjectSyncStatus {
            project_id: "project-1".into(),
            remote_url: "https://example.invalid/repo.git".into(),
            branch: "main".into(),
            local_base_commit: "a".repeat(40),
            remote_commit: Some("b".repeat(40)),
            state,
            last_fetched_at: Some("2026-12-21T00:00:00Z".into()),
            last_error: None,
        }
    }

    #[test]
    fn classification_covers_all_sync_states() {
        let base = "a".repeat(40);
        let remote = "b".repeat(40);
        assert_eq!(
            classify_sync(&base, Some(&base), true, false),
            ProjectSyncState::UpToDate
        );
        assert_eq!(
            classify_sync(&base, Some(&remote), true, false),
            ProjectSyncState::Behind
        );
        assert_eq!(
            classify_sync(&base, Some(&remote), true, true),
            ProjectSyncState::Diverged
        );
        assert_eq!(
            classify_sync(&base, Some(&remote), false, false),
            ProjectSyncState::Diverged
        );
        assert_eq!(
            classify_sync(&base, Some(&base), true, true),
            ProjectSyncState::LocalOnly
        );
        assert_eq!(
            classify_sync(&base, None, false, true),
            ProjectSyncState::LocalOnly
        );
        assert_eq!(
            classify_sync(&base, None, false, false),
            ProjectSyncState::Unknown
        );
    }

    #[test]
    fn state_strings_roundtrip_and_serde_is_uppercase() {
        for state in ProjectSyncState::ALL {
            assert_eq!(ProjectSyncState::parse(state.as_str()).unwrap(), state);
            let json = serde_json::to_string(&state).unwrap();
            assert_eq!(json, format!("\"{}\"", state.as_str()));
        }
        assert!(ProjectSyncState::parse("stale").is_err());
    }

    #[test]
    fn validation_accepts_valid_status_and_requires_fetch_error_detail() {
        let valid = status(ProjectSyncState::Behind);
        valid.validate().unwrap();
        let encoded = serde_json::to_string(&valid).unwrap();
        let decoded: ProjectSyncStatus = serde_json::from_str(&encoded).unwrap();
        assert_eq!(decoded, valid);

        let fetch_error = status(ProjectSyncState::FetchError);
        assert!(fetch_error.validate().is_err());
        let mut with_error = fetch_error;
        with_error.last_error = Some("network unavailable".into());
        with_error.validate().unwrap();

        let mut bad_commit = status(ProjectSyncState::UpToDate);
        bad_commit.local_base_commit = "not-a-commit".into();
        assert!(bad_commit.validate().is_err());

        let mut bad_remote = status(ProjectSyncState::UpToDate);
        bad_remote.remote_commit = Some("../bad".into());
        assert!(bad_remote.validate().is_err());

        let mut bad_branch = status(ProjectSyncState::UpToDate);
        bad_branch.branch = " ".into();
        assert!(bad_branch.validate().is_err());
    }
}
