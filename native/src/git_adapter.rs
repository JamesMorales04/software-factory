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
//! The adapter is wired into repository identity reads. Candidate diff and
//! project-file reads still use the hardened CLI until their equivalence and
//! worktree/lineage slices pass independent review.
//!
//! `canonicalize` followed by `open` is not a TOCTOU-free capability boundary:
//! a path can be replaced between those calls. This adapter is TRUSTED_LOCAL
//! and grants no isolation, authorization or acceptance.

use std::{
    collections::BTreeSet,
    fmt,
    path::{Path, PathBuf},
};

use gix::bstr::ByteSlice;

/// Maximum supported hexadecimal object id length (SHA-256).
pub const MAX_OBJECT_ID_HEX_LEN: usize = 64;
/// Minimum supported hexadecimal object id length (SHA-1).
pub const MIN_OBJECT_ID_HEX_LEN: usize = 40;
/// Maximum number of parents accepted from one commit.
pub const MAX_PARENTS: usize = 64;
/// Maximum decoded commit object size accepted by the adapter.
pub const MAX_COMMIT_OBJECT_BYTES: usize = 1024 * 1024;
/// Maximum encoded length of a symbolic HEAD reference name.
pub const MAX_REFERENCE_BYTES: usize = 1024;
/// Object-data allocation ceiling passed to `gix`.
pub const MAX_OBJECT_ALLOC_BYTES: usize = 8 * 1024 * 1024;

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
    #[error("Git object id length {actual} does not match repository hash length {expected}")]
    HashLengthMismatch { expected: usize, actual: usize },
    #[error("Git object {0} was not found")]
    ObjectNotFound(String),
    #[error("Git reference {0} was not found or does not resolve to a commit")]
    ReferenceNotFound(String),
    #[error("Git object {id} is not a commit")]
    NotACommit { id: String },
    #[error("commit {id} has more than {max} parents")]
    TooManyParents { id: String, max: usize },
    #[error("commit {id} exceeds the {max}-byte object bound")]
    CommitTooLarge { id: String, max: usize },
    #[error("HEAD reference name exceeds the {max}-byte bound")]
    ReferenceTooLong { max: usize },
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
            return Err(GitReadError::InvalidPath("path must be a directory".into()));
        }
        let alloc_limit = format!("gitoxide.objects.allocLimit={MAX_OBJECT_ALLOC_BYTES}");
        let options = gix::open::Options::isolated()
            .bail_if_untrusted(true)
            .strict_config(true)
            .cli_overrides(["core.useReplaceRefs=false".to_owned(), alloc_limit]);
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

    /// Whether the opened repository is bare.
    pub fn is_bare(&self) -> bool {
        self.repository.is_bare()
    }

    /// Resolve one repository reference to its peeled commit.
    ///
    /// Partial reference names are resolved by Git's normal ref lookup
    /// (`main`, `heads/main`, `refs/heads/main`, a tag name, and so on).
    /// Revision expressions such as `HEAD^` or `main..other` and abbreviated
    /// object ids are not parsed here; callers validate base-ref shape before
    /// calling. A full object id is accepted as a fallback after ref lookup and
    /// is peeled/validated through [`Self::commit`], including its parent/object
    /// bounds.
    pub fn resolve_ref_commit(&self, reference: &str) -> Result<GitObjectId, GitReadError> {
        match self.repository.find_reference(reference) {
            Ok(mut resolved) => {
                let commit = resolved.peel_to_commit().map_err(|error| {
                    GitReadError::Read(format!("reference {reference}: {error}"))
                })?;
                Ok(GitObjectId(commit.id().detach().to_hex().to_string()))
            }
            Err(error) if error.is_not_found() => {
                let id = GitObjectId::parse(reference)
                    .map_err(|_| GitReadError::ReferenceNotFound(reference.to_owned()))?;
                self.commit(&id)?;
                Ok(id)
            }
            Err(error) => Err(GitReadError::Read(format!(
                "reference {reference}: {error}"
            ))),
        }
    }

    /// Return the sorted root commits reachable from HEAD, matching
    /// `git rev-list --max-parents=0 HEAD`. Shallow-boundary commits are roots
    /// because their recorded parents are not available in a shallow clone.
    pub fn root_commits(&self) -> Result<Vec<GitObjectId>, GitReadError> {
        let head = self.repository.head_id().map_err(|error| {
            if error.is_not_found() {
                GitReadError::UnbornHead
            } else {
                GitReadError::Read(format!("HEAD: {error}"))
            }
        })?;
        let shallow_roots: BTreeSet<gix::ObjectId> = self
            .repository
            .shallow_commits()
            .map_err(|error| GitReadError::Read(format!("shallow commits: {error}")))?
            .as_ref()
            .map(|commits| commits.iter().copied().collect())
            .unwrap_or_default();
        let walk = self
            .repository
            .rev_walk([head.detach()])
            .all()
            .map_err(|error| GitReadError::Read(format!("root walk: {error}")))?;
        let mut roots = Vec::new();
        for info in walk {
            let info = info.map_err(|error| GitReadError::Read(format!("root walk: {error}")))?;
            if info.parent_ids.is_empty() || shallow_roots.contains(&info.id) {
                roots.push(GitObjectId(info.id.to_hex().to_string()));
            }
        }
        roots.sort();
        Ok(roots)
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
            Some(name) => {
                let name = name.as_bstr();
                if name.len() > MAX_REFERENCE_BYTES {
                    return Err(GitReadError::ReferenceTooLong {
                        max: MAX_REFERENCE_BYTES,
                    });
                }
                Some(
                    name.to_str()
                        .map_err(|_| {
                            GitReadError::Read("HEAD reference name is not valid UTF-8".into())
                        })?
                        .to_owned(),
                )
            }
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
        let expected = self.repository.object_hash().len_in_hex();
        let actual = id.as_str().len();
        if actual != expected {
            return Err(GitReadError::HashLengthMismatch { expected, actual });
        }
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
    if commit.data.len() > MAX_COMMIT_OBJECT_BYTES {
        return Err(GitReadError::CommitTooLarge {
            id: id.to_string(),
            max: MAX_COMMIT_OBJECT_BYTES,
        });
    }
    let tree = commit
        .tree_id()
        .map_err(|error| GitReadError::Read(format!("commit {id} tree: {error}")))?;
    let tree = GitObjectId(tree.detach().to_hex().to_string());
    let mut parents = Vec::new();
    for parent in commit.parent_ids() {
        if parents.len() == MAX_PARENTS {
            return Err(GitReadError::TooManyParents {
                id: id.to_string(),
                max: MAX_PARENTS,
            });
        }
        parents.push(GitObjectId(parent.detach().to_hex().to_string()));
    }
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
    fn sha256_shaped_ids_are_shape_valid_and_checked_at_lookup() {
        assert!(GitObjectId::parse(&"a".repeat(64)).is_ok());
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
