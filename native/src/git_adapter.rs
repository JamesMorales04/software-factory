//! Bounded, read-only Git object access backed by `gix`.
//!
//! This is the first slice of the Git adapter migration. It only exposes
//! immutable commit metadata: the exact commit id, tree id and ordered parent
//! ids. It never writes, checks out, resolves a caller-supplied revision or
//! grants execution authority. Repository identity, candidate binding and
//! acceptance remain Core-owned.
//!
//! Reads deliberately run with isolated Git configuration:
//!
//! - global, system, XDG and environment configuration are not loaded;
//! - repository-local configuration is parsed strictly;
//! - a repository not owned by the current user is refused;
//! - replacement objects are disabled explicitly.
//!
//! The adapter is not wired into runtime code yet. A cutover requires parity
//! tests, independent review and the remaining worktree/lineage slices.

use std::{
    fmt,
    path::{Path, PathBuf},
};

use gix::bstr::ByteSlice;

/// Maximum supported hexadecimal object id length (SHA-256).
pub const MAX_OBJECT_ID_HEX_LEN: usize = 64;
/// Minimum supported hexadecimal object id length (SHA-1).
pub const MIN_OBJECT_ID_HEX_LEN: usize = 40;

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum GitReadError {
    #[error("repository path is invalid: {0}")]
    InvalidPath(String),
    #[error("repository cannot be opened safely: {0}")]
    Open(String),
    #[error("repository HEAD is unborn")]
    UnbornHead,
    #[error("Git object id is invalid: {0}")]
    InvalidObjectId(String),
    #[error("Git object {0} was not found")]
    ObjectNotFound(String),
    #[error("Git object {id} is not a commit")]
    NotACommit { id: String },
    #[error("Git read failed: {0}")]
    Read(String),
}

/// A validated full Git object id.
///
/// The value is normalized to lowercase hexadecimal. Repository-specific hash
/// support is checked when the id is looked up.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct GitObjectId(String);

impl GitObjectId {
    pub fn parse(value: &str) -> Result<Self, GitReadError> {
        let normalized = value.to_ascii_lowercase();
        if !matches!(
            normalized.len(),
            MIN_OBJECT_ID_HEX_LEN | MAX_OBJECT_ID_HEX_LEN
        ) || !normalized.bytes().all(|byte| byte.is_ascii_hexdigit())
        {
            return Err(GitReadError::InvalidObjectId(value.to_owned()));
        }
        gix::ObjectId::from_hex(normalized.as_bytes())
            .map_err(|_| GitReadError::InvalidObjectId(value.to_owned()))?;
        Ok(Self(normalized))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    fn to_gix(&self) -> Result<gix::ObjectId, GitReadError> {
        gix::ObjectId::from_hex(self.0.as_bytes())
            .map_err(|_| GitReadError::InvalidObjectId(self.0.clone()))
    }
}

impl fmt::Display for GitObjectId {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}

/// Immutable commit metadata used by the read-only Git projection.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GitCommitRead {
    pub commit: GitObjectId,
    pub tree: GitObjectId,
    /// Parents in the exact order recorded by the commit object.
    pub parents: Vec<GitObjectId>,
}

/// Resolved HEAD plus its immutable commit metadata.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GitHeadRead {
    /// Full reference name for a symbolic HEAD, or `None` for a detached HEAD.
    pub reference: Option<String>,
    pub commit: GitCommitRead,
}

/// Read-only handle for one already-registered repository path.
pub struct GitReader {
    repository: gix::Repository,
    path: PathBuf,
}

impl fmt::Debug for GitReader {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("GitReader")
            .field("path", &self.path)
            .finish_non_exhaustive()
    }
}

impl GitReader {
    /// Open the exact repository at `path`, without searching parent
    /// directories and without applying Git environment overrides.
    pub fn open(path: impl AsRef<Path>) -> Result<Self, GitReadError> {
        let path = path.as_ref();
        if path.as_os_str().is_empty() {
            return Err(GitReadError::InvalidPath("path is required".into()));
        }
        let path = std::fs::canonicalize(path)
            .map_err(|error| GitReadError::InvalidPath(error.to_string()))?;
        if !path.is_dir() {
            return Err(GitReadError::InvalidPath(
                "path must be a directory".into(),
            ));
        }
        let options = gix::open::Options::isolated()
            .bail_if_untrusted(true)
            .strict_config(true)
            .cli_overrides(["core.useReplaceRefs=false"]);
        let repository = gix::open_opts(path.clone(), options).map_err(|error| {
            if error.is_permission_denied() {
                GitReadError::Open(
                    "repository is not owned by the current user or is not trusted".into(),
                )
            } else {
                GitReadError::Open(error.to_string())
            }
        })?;
        Ok(Self { repository, path })
    }

    /// Canonical repository worktree or Git directory path.
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Resolve HEAD and return its exact commit, tree and ordered parents.
    pub fn head(&self) -> Result<GitHeadRead, GitReadError> {
        let mut head = self.repository.head().map_err(|error| {
            if error.is_not_found() {
                GitReadError::UnbornHead
            } else {
                GitReadError::Read(format!("HEAD: {error}"))
            }
        })?;
        if head.is_unborn() {
            return Err(GitReadError::UnbornHead);
        }
        let reference = match head.referent_name() {
            Some(name) => Some(
                name.as_bstr()
                    .to_str()
                    .map_err(|_| {
                        GitReadError::Read("HEAD reference name is not valid UTF-8".into())
                    })?
                    .to_owned(),
            ),
            None => None,
        };
        let commit = head
            .peel_to_commit()
            .map_err(|error| GitReadError::Read(format!("HEAD commit: {error}")))?;
        Ok(GitHeadRead {
            reference,
            commit: read_commit(commit)?,
        })
    }

    /// Read one exact commit object. The id must be a full object id; short
    /// prefixes and revision expressions are intentionally unsupported.
    pub fn commit(&self, id: &GitObjectId) -> Result<GitCommitRead, GitReadError> {
        let object_id = id.to_gix()?;
        let object = self
            .repository
            .find_object(object_id)
            .map_err(|error| lookup_error(id, error))?;
        if object.kind != gix::objs::Kind::Commit {
            return Err(GitReadError::NotACommit { id: id.to_string() });
        }
        let commit = object
            .try_into_commit()
            .map_err(|error| GitReadError::Read(format!("commit {id}: {error}")))?;
        read_commit(commit)
    }
}

fn read_commit(commit: gix::Commit<'_>) -> Result<GitCommitRead, GitReadError> {
    let id = GitObjectId(commit.id().detach().to_hex().to_string());
    let tree = commit
        .tree_id()
        .map_err(|error| GitReadError::Read(format!("commit {id} tree: {error}")))?;
    let tree = GitObjectId(tree.detach().to_hex().to_string());
    let parents = commit
        .parent_ids()
        .map(|parent| GitObjectId(parent.detach().to_hex().to_string()))
        .collect();
    Ok(GitCommitRead {
        commit: id,
        tree,
        parents,
    })
}

fn lookup_error(id: &GitObjectId, error: gix::Error) -> GitReadError {
    if error.is_not_found() {
        GitReadError::ObjectNotFound(id.to_string())
    } else {
        GitReadError::Read(format!("object {id}: {error}"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn object_ids_are_normalized_and_shape_checked() {
        let id = GitObjectId::parse(&"A".repeat(40)).unwrap();
        assert_eq!(id.as_str(), "a".repeat(40).as_str());
        let short = "a".repeat(39);
        let non_hex = "g".repeat(40);
        for invalid in ["", "abc", short.as_str(), non_hex.as_str(), "HEAD"] {
            assert_eq!(
                GitObjectId::parse(invalid),
                Err(GitReadError::InvalidObjectId(invalid.to_owned()))
            );
        }
    }

    #[test]
    fn sha256_shaped_ids_are_rejected_without_sha256_support() {
        assert!(GitObjectId::parse(&"a".repeat(64)).is_err());
    }

    #[test]
    fn empty_path_is_rejected_before_git_access() {
        match GitReader::open("") {
            Err(GitReadError::InvalidPath(message)) => {
                assert_eq!(message, "path is required");
            }
            other => panic!("expected InvalidPath, got {other:?}"),
        }
    }
}
