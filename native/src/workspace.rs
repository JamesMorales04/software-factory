//! Factory-owned disposable Git worktrees for individual Attempts.
//!
//! A Git worktree is a source-control boundary only. This module does not
//! provide process, filesystem, network, or credential isolation.

use std::{
    ffi::OsStr,
    fs,
    path::{Component, Path, PathBuf},
    process::{Command, Output},
};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

pub const MAX_CANDIDATE_DIFF_BYTES: usize = 512 * 1024;

#[derive(Debug, thiserror::Error)]
pub enum WorkspaceError {
    #[error("workspace I/O: {0}")]
    Io(#[from] std::io::Error),
    #[error("git command failed ({command}): {stderr}")]
    Git { command: String, stderr: String },
    #[error("invalid workspace configuration: {0}")]
    Invalid(String),
    #[error("attempt workspace cleanup failed: {0}")]
    Cleanup(String),
    #[error("conflict-free integration failed: {0}")]
    Conflict(String),
}

#[derive(Debug, Clone)]
pub struct WorkspaceAllocator {
    repository: PathBuf,
    workspace_root: PathBuf,
}

#[derive(Debug)]
pub struct AttemptWorkspace {
    repository: PathBuf,
    path: PathBuf,
    attempt_id: String,
    base_commit: String,
    cleaned: bool,
}

/// Commit and tree identities are immutable Git object IDs.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CandidateRevision {
    pub commit_sha: String,
    pub tree_sha: String,
}

/// Independently verified single-parent candidate claim from a registered
/// repository. The caller still owns ActionSpec, path and evidence checks.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct VerifiedCandidate {
    pub commit_sha: String,
    pub tree_sha: String,
    pub parent_sha: String,
}

/// Exact integrated-candidate identity produced by deterministic, provider-free
/// Git integration. Parent order is recorded; the first parent is the frozen
/// base and the remainder are the integrated unit candidates.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct IntegratedCandidate {
    pub commit_sha: String,
    pub tree_sha: String,
    pub parent_shas: Vec<String>,
}

/// Integrate independent candidate commits in a Factory-owned temporary
/// worktree. No model, provider session or shell interpolation is involved.
/// Arguments are sorted and de-duplicated so scheduling order cannot change the
/// result. Fixed author/committer dates and an explicit message keep the
/// integrated commit deterministic for identical inputs.
pub fn integrate_candidates(
    repository: &Path,
    frozen_base: &str,
    candidates: &[String],
    workspace_root: &Path,
) -> Result<IntegratedCandidate, WorkspaceError> {
    if candidates.len() < 2 {
        return Err(WorkspaceError::Invalid(
            "integration requires at least two candidate commits".into(),
        ));
    }
    let repository = repository.canonicalize()?;
    let base = resolve_commit(&repository, frozen_base)?;
    let mut expected = candidates.to_vec();
    expected.sort();
    if expected.windows(2).any(|pair| pair[0] == pair[1]) {
        return Err(WorkspaceError::Invalid(
            "integration candidate list contains duplicates".into(),
        ));
    }
    let mut resolved = Vec::with_capacity(expected.len());
    for candidate in &expected {
        let commit = resolve_commit(&repository, candidate)?;
        if commit.eq_ignore_ascii_case(&base) {
            return Err(WorkspaceError::Invalid(
                "integration candidate is the frozen base".into(),
            ));
        }
        resolved.push(commit);
    }

    let allocator = WorkspaceAllocator::new(&repository, workspace_root)?;
    let attempt_id = format!("integrate-{}", uuid::Uuid::new_v4().simple());
    let mut workspace = allocator.allocate(&attempt_id, &base)?;
    let message = format!(
        "factory: integrate unit candidates\n\n{}",
        resolved.join(" ")
    );
    let mut arguments = vec![
        "-c".to_owned(),
        "user.name=Factory Integration".to_owned(),
        "-c".to_owned(),
        "user.email=factory-integration@example.invalid".to_owned(),
        "-c".to_owned(),
        "commit.gpgsign=false".to_owned(),
        "merge".to_owned(),
        "--no-ff".to_owned(),
        "--no-edit".to_owned(),
        "-m".to_owned(),
        message,
    ];
    arguments.extend(resolved.iter().cloned());
    let merge = git_with_dates(workspace.path(), &arguments);
    if let Err(error) = merge {
        let _ = git(
            workspace.path(),
            [OsStr::new("merge"), OsStr::new("--abort")],
        );
        let cleanup = workspace.cleanup();
        let detail = match cleanup {
            Ok(()) => format!("merge failed: {error}"),
            Err(cleanup) => format!("merge failed: {error}; cleanup failed: {cleanup}"),
        };
        return Err(WorkspaceError::Conflict(detail));
    }
    let identity = git(
        workspace.path(),
        [
            OsStr::new("show"),
            OsStr::new("-s"),
            OsStr::new("--format=%H%n%T%n%P"),
            OsStr::new("HEAD"),
        ],
    )?;
    let identity = String::from_utf8(identity.stdout)
        .map_err(|error| WorkspaceError::Invalid(format!("non-UTF-8 integration: {error}")))?;
    let mut lines = identity.lines();
    let commit_sha = lines
        .next()
        .ok_or_else(|| WorkspaceError::Invalid("integration produced no commit".into()))?
        .to_owned();
    let tree_sha = lines
        .next()
        .ok_or_else(|| WorkspaceError::Invalid("integration produced no tree".into()))?
        .to_owned();
    let parent_shas: Vec<String> = lines
        .next()
        .ok_or_else(|| WorkspaceError::Invalid("integration produced no parents".into()))?
        .split_whitespace()
        .map(str::to_owned)
        .collect();
    workspace.cleanup()?;
    let mut expected_parents = Vec::with_capacity(resolved.len() + 1);
    expected_parents.push(base);
    expected_parents.extend(resolved);
    if parent_shas != expected_parents {
        return Err(WorkspaceError::Invalid(format!(
            "integrated candidate parents {parent_shas:?} do not match {:?}",
            expected_parents
        )));
    }
    Ok(IntegratedCandidate {
        commit_sha,
        tree_sha,
        parent_shas,
    })
}

/// Verify a Worker-supplied integrated candidate claim. Unlike a unit
/// candidate, an integrated candidate has the frozen base plus every expected
/// unit candidate as direct parents, in the same deterministic order.
pub fn verify_integrated_candidate(
    repository: &Path,
    frozen_base: &str,
    commit_sha: &str,
    tree_sha: &str,
    expected_candidates: &[String],
) -> Result<IntegratedCandidate, WorkspaceError> {
    if expected_candidates.len() < 2 {
        return Err(WorkspaceError::Invalid(
            "integrated candidate requires at least two expected candidates".into(),
        ));
    }
    if !is_object_id(commit_sha) || !is_object_id(tree_sha) {
        return Err(WorkspaceError::Invalid(
            "integrated commit and tree must be full Git object IDs".into(),
        ));
    }
    let repository = repository.canonicalize()?;
    let base = resolve_commit(&repository, frozen_base)?;
    let commit = resolve_commit(&repository, commit_sha)?;
    let resolved_tree = String::from_utf8(
        git(
            &repository,
            [
                OsStr::new("show"),
                OsStr::new("-s"),
                OsStr::new("--format=%T"),
                OsStr::new(&commit),
            ],
        )?
        .stdout,
    )
    .map_err(|error| WorkspaceError::Invalid(format!("non-UTF-8 tree ID: {error}")))?;
    if !resolved_tree.trim().eq_ignore_ascii_case(tree_sha) {
        return Err(WorkspaceError::Invalid(
            "integrated tree does not match the claimed commit".into(),
        ));
    }
    let mut expected = expected_candidates.to_vec();
    expected.sort();
    let mut resolved = Vec::with_capacity(expected.len());
    for candidate in &expected {
        resolved.push(resolve_commit(&repository, candidate)?);
    }
    let parents = String::from_utf8(
        git(
            &repository,
            [
                OsStr::new("show"),
                OsStr::new("-s"),
                OsStr::new("--format=%P"),
                OsStr::new(&commit),
            ],
        )?
        .stdout,
    )
    .map_err(|error| WorkspaceError::Invalid(format!("non-UTF-8 parents: {error}")))?;
    let parent_shas: Vec<String> = parents.split_whitespace().map(str::to_owned).collect();
    let mut expected_parents = Vec::with_capacity(resolved.len() + 1);
    expected_parents.push(base);
    expected_parents.extend(resolved);
    if parent_shas != expected_parents {
        return Err(WorkspaceError::Invalid(
            "integrated candidate lineage does not match the frozen base and expected units".into(),
        ));
    }
    Ok(IntegratedCandidate {
        commit_sha: commit,
        tree_sha: resolved_tree.trim().to_owned(),
        parent_shas,
    })
}

/// Bounded repository-relative paths under one prefix at an exact commit.
/// Used to give the independent reviewer relevant unchanged source context.
pub fn candidate_paths(
    repository: &Path,
    commit_sha: &str,
    prefix: &str,
    max_paths: usize,
) -> Result<Vec<String>, WorkspaceError> {
    if !is_object_id(commit_sha) {
        return Err(WorkspaceError::Invalid(
            "candidate paths require a full Git commit ID".into(),
        ));
    }
    if prefix.is_empty() || !is_safe_repository_path(prefix) {
        return Err(WorkspaceError::Invalid(format!(
            "candidate path prefix is unsafe: {prefix:?}"
        )));
    }
    let max_paths = max_paths.clamp(1, 512);
    let repository = repository.canonicalize()?;
    let output = git(
        &repository,
        [
            OsStr::new("ls-tree"),
            OsStr::new("-r"),
            OsStr::new("-z"),
            OsStr::new("--name-only"),
            OsStr::new(commit_sha),
            OsStr::new("--"),
            OsStr::new(prefix),
        ],
    )?;
    let mut paths = Vec::new();
    for entry in output.stdout.split(|byte| *byte == 0) {
        if entry.is_empty() || paths.len() >= max_paths {
            continue;
        }
        let path = String::from_utf8_lossy(entry);
        if is_safe_repository_path(&path) && !paths.iter().any(|candidate| candidate == &path) {
            paths.push(path.into_owned());
        }
    }
    Ok(paths)
}

fn git_with_dates(cwd: &Path, args: &[String]) -> Result<Output, WorkspaceError> {
    let display = format!("git {}", args.join(" "));
    let mut command = hardened_git();
    command
        .args([
            "-c",
            "core.hooksPath=/dev/null",
            "-c",
            "core.fsmonitor=false",
            "-c",
            "commit.gpgsign=false",
        ])
        .args(args)
        .current_dir(cwd)
        .env("GIT_AUTHOR_DATE", "2000-01-01T00:00:00 +0000")
        .env("GIT_COMMITTER_DATE", "2000-01-01T00:00:00 +0000");
    let output = command.output()?;
    if !output.status.success() {
        return Err(WorkspaceError::Git {
            command: display,
            stderr: String::from_utf8_lossy(&output.stderr).trim().into(),
        });
    }
    Ok(output)
}

/// Paths changed by a candidate relative to the frozen base. Renames are
/// reported explicitly rather than collapsed, and every path must be a safe
/// repository-relative path.
pub fn changed_paths(
    repository: &Path,
    base: &str,
    commit: &str,
) -> Result<Vec<String>, WorkspaceError> {
    let repository = repository.canonicalize()?;
    let output = git(
        &repository,
        [
            OsStr::new("diff"),
            OsStr::new("--raw"),
            OsStr::new("-z"),
            OsStr::new("--no-renames"),
            OsStr::new(base),
            OsStr::new(commit),
        ],
    )?;
    let mut parts = output.stdout.split(|byte| *byte == 0);
    let mut paths = Vec::new();
    while let Some(metadata) = parts.next() {
        if metadata.is_empty() {
            continue;
        }
        let path = parts
            .next()
            .ok_or_else(|| WorkspaceError::Invalid("raw Git diff is missing a path".into()))?;
        let metadata = String::from_utf8_lossy(metadata);
        let fields: Vec<&str> = metadata
            .trim_start_matches(':')
            .split_whitespace()
            .collect();
        if fields.len() < 2 {
            return Err(WorkspaceError::Invalid("malformed raw Git diff".into()));
        }
        let old_mode = fields[0];
        let new_mode = fields[1];
        if matches!(old_mode, "120000" | "160000") || matches!(new_mode, "120000" | "160000") {
            return Err(WorkspaceError::Invalid(
                "candidate changes a symlink or gitlink entry".into(),
            ));
        }
        let path = String::from_utf8(path.to_vec())
            .map_err(|error| WorkspaceError::Invalid(format!("non-UTF-8 path: {error}")))?;
        if !is_safe_repository_path(&path) {
            return Err(WorkspaceError::Invalid(format!(
                "candidate changed an unsafe path: {path:?}"
            )));
        }
        paths.push(path);
    }
    if paths.is_empty() {
        return Err(WorkspaceError::Invalid(
            "candidate contains no changed paths".into(),
        ));
    }
    Ok(paths)
}

/// Hash the exact recursive tree listing of a commit. The digest is stable
/// across clones and independent of the checkout filesystem.
pub fn content_digest(repository: &Path, commit_sha: &str) -> Result<String, WorkspaceError> {
    if !is_object_id(commit_sha) {
        return Err(WorkspaceError::Invalid(
            "content digest requires a full Git commit ID".into(),
        ));
    }
    let repository = repository.canonicalize()?;
    let output = git(
        &repository,
        [
            OsStr::new("ls-tree"),
            OsStr::new("-r"),
            OsStr::new("--full-tree"),
            OsStr::new(commit_sha),
        ],
    )?;
    let digest = Sha256::digest(&output.stdout);
    Ok(digest.iter().map(|byte| format!("{byte:02x}")).collect())
}

/// Bounded unified diff between the frozen base and one candidate commit.
pub fn diff(
    repository: &Path,
    base: &str,
    commit: &str,
) -> Result<(String, usize), WorkspaceError> {
    if !is_object_id(base) || !is_object_id(commit) {
        return Err(WorkspaceError::Invalid(
            "candidate diff requires full Git object IDs".into(),
        ));
    }
    let repository = repository.canonicalize()?;
    let output = git(
        &repository,
        [
            OsStr::new("diff"),
            OsStr::new("--no-ext-diff"),
            OsStr::new("--no-renames"),
            OsStr::new(base),
            OsStr::new(commit),
        ],
    )?;
    let bytes = output.stdout.len();
    if bytes > MAX_CANDIDATE_DIFF_BYTES {
        return Err(WorkspaceError::Invalid(format!(
            "candidate diff exceeds {MAX_CANDIDATE_DIFF_BYTES} bytes"
        )));
    }
    let diff = String::from_utf8(output.stdout)
        .map_err(|error| WorkspaceError::Invalid(format!("non-UTF-8 candidate diff: {error}")))?;
    Ok((diff, bytes))
}

/// Bounded `git diff --stat` summary for the exact candidate.
pub fn diff_stat(repository: &Path, base: &str, commit: &str) -> Result<String, WorkspaceError> {
    if !is_object_id(base) || !is_object_id(commit) {
        return Err(WorkspaceError::Invalid(
            "candidate diff stat requires full Git object IDs".into(),
        ));
    }
    let repository = repository.canonicalize()?;
    let output = git(
        &repository,
        [
            OsStr::new("diff"),
            OsStr::new("--stat"),
            OsStr::new("--no-renames"),
            OsStr::new(base),
            OsStr::new(commit),
        ],
    )?;
    let stat = String::from_utf8(output.stdout)
        .map_err(|error| WorkspaceError::Invalid(format!("non-UTF-8 diff stat: {error}")))?;
    let summary = stat
        .lines()
        .rev()
        .find(|line| !line.trim().is_empty())
        .unwrap_or_default()
        .trim();
    Ok(summary.chars().take(512).collect())
}

/// Read one bounded UTF-8 file blob from an exact candidate commit. Symlinks,
/// gitlinks, binary blobs and files above the byte budget are excluded.
pub fn candidate_file(
    repository: &Path,
    commit_sha: &str,
    path: &str,
    max_bytes: usize,
) -> Result<Option<String>, WorkspaceError> {
    if !is_object_id(commit_sha) {
        return Err(WorkspaceError::Invalid(
            "candidate file requires a full Git commit ID".into(),
        ));
    }
    if !is_safe_repository_path(path) {
        return Err(WorkspaceError::Invalid(format!(
            "candidate file path is unsafe: {path:?}"
        )));
    }
    let repository = repository.canonicalize()?;
    let listing = git(
        &repository,
        [
            OsStr::new("ls-tree"),
            OsStr::new("-z"),
            OsStr::new(commit_sha),
            OsStr::new("--"),
            OsStr::new(path),
        ],
    )?;
    let Some(entry) = listing
        .stdout
        .split(|byte| *byte == 0)
        .find(|entry| !entry.is_empty())
    else {
        return Ok(None);
    };
    let entry = String::from_utf8_lossy(entry);
    let metadata = entry
        .split_once('\t')
        .map(|(metadata, _)| metadata)
        .unwrap_or_default();
    let fields: Vec<&str> = metadata.split_whitespace().collect();
    if fields.len() != 3 || matches!(fields[0], "120000" | "160000") || fields[1] != "blob" {
        return Ok(None);
    }
    let object = fields[2];
    let size = git(
        &repository,
        [OsStr::new("cat-file"), OsStr::new("-s"), OsStr::new(object)],
    )?;
    let size: usize = String::from_utf8_lossy(&size.stdout)
        .trim()
        .parse()
        .map_err(|_| WorkspaceError::Invalid("candidate file size is invalid".into()))?;
    if size > max_bytes {
        return Ok(None);
    }
    let blob = git(
        &repository,
        [
            OsStr::new("cat-file"),
            OsStr::new("blob"),
            OsStr::new(object),
        ],
    )?;
    if blob.stdout.contains(&0) {
        return Ok(None);
    }
    String::from_utf8(blob.stdout)
        .map(Some)
        .map_err(|_| WorkspaceError::Invalid("candidate file is not UTF-8".into()))
}

/// Added lines from a unified diff, excluding file headers.
pub fn added_lines(diff: &str) -> Vec<&str> {
    diff.lines()
        .filter(|line| !line.starts_with("+++") && !line.starts_with("---"))
        .filter_map(|line| line.strip_prefix('+'))
        .collect()
}

/// Verify a Worker's candidate claim directly against the registered Git
/// repository. This proves object identity and parentage only; it does not
/// prove who authored the commit, that it is in scope, or that it passed
/// quality checks. Multi-parent integrated candidates are rejected here until
/// the deterministic integration path records an explicit lineage type.
pub fn verify_candidate_commit(
    repository: &Path,
    frozen_base: &str,
    commit_sha: &str,
    tree_sha: &str,
) -> Result<VerifiedCandidate, WorkspaceError> {
    if !is_object_id(commit_sha) || !is_object_id(tree_sha) {
        return Err(WorkspaceError::Invalid(
            "candidate commit and tree must be full Git object IDs".into(),
        ));
    }
    let repository = repository.canonicalize()?;
    if !repository.is_dir() {
        return Err(WorkspaceError::Invalid(
            "registered repository is not a directory".into(),
        ));
    }
    let base = resolve_commit(&repository, frozen_base)?;
    let commit = resolve_commit(&repository, commit_sha)?;
    if commit.eq_ignore_ascii_case(&base) {
        return Err(WorkspaceError::Invalid(
            "candidate contains no committed change from the frozen base".into(),
        ));
    }
    let resolved_tree = git(
        &repository,
        [
            OsStr::new("show"),
            OsStr::new("-s"),
            OsStr::new("--format=%T"),
            OsStr::new(&commit),
        ],
    )?;
    let resolved_tree = String::from_utf8(resolved_tree.stdout)
        .map_err(|error| WorkspaceError::Invalid(format!("non-UTF-8 tree ID: {error}")))?;
    let resolved_tree = resolved_tree.trim();
    if !resolved_tree.eq_ignore_ascii_case(tree_sha) {
        return Err(WorkspaceError::Invalid(
            "candidate tree does not match the claimed commit".into(),
        ));
    }
    let ancestry = git(
        &repository,
        [
            OsStr::new("rev-list"),
            OsStr::new("--parents"),
            OsStr::new("-n"),
            OsStr::new("1"),
            OsStr::new(&commit),
        ],
    )?;
    let ancestry = String::from_utf8(ancestry.stdout)
        .map_err(|error| WorkspaceError::Invalid(format!("non-UTF-8 ancestry: {error}")))?;
    let mut ids = ancestry.split_whitespace();
    let resolved = ids.next().unwrap_or_default();
    let parent = ids.next();
    if !resolved.eq_ignore_ascii_case(&commit)
        || parent.is_none_or(|parent| !parent.eq_ignore_ascii_case(&base))
        || ids.next().is_some()
    {
        return Err(WorkspaceError::Invalid(
            "candidate must be a single commit whose only parent is the frozen base".into(),
        ));
    }
    Ok(VerifiedCandidate {
        commit_sha: commit,
        tree_sha: resolved_tree.to_owned(),
        parent_sha: base,
    })
}

impl WorkspaceAllocator {
    /// Construct an allocator for a registered repository and Factory-owned
    /// workspace directory. The workspace directory must not be inside the
    /// registered repository.
    pub fn new(
        registered_repo: impl AsRef<Path>,
        workspace_root: impl AsRef<Path>,
    ) -> Result<Self, WorkspaceError> {
        let repository = registered_repo.as_ref().canonicalize()?;
        if !repository.is_dir() {
            return Err(WorkspaceError::Invalid(
                "registered repository is not a directory".into(),
            ));
        }
        let top = git(
            &repository,
            [OsStr::new("rev-parse"), OsStr::new("--show-toplevel")],
        )?;
        let top = String::from_utf8(top.stdout).map_err(|error| {
            WorkspaceError::Invalid(format!("Git returned a non-UTF-8 repository path: {error}"))
        })?;
        let top = top.strip_suffix('\n').unwrap_or(&top);
        let top = PathBuf::from(top);
        let top = top.canonicalize()?;
        if top != repository {
            return Err(WorkspaceError::Invalid(
                "registered path must be the Git repository root".into(),
            ));
        }

        let requested_root = absolute_path(workspace_root.as_ref())?;
        reject_symlink_components(&requested_root)?;
        fs::create_dir_all(&requested_root)?;
        let workspace_root = requested_root.canonicalize()?;
        if workspace_root.starts_with(&repository) {
            return Err(WorkspaceError::Invalid(
                "workspace root cannot be inside the registered repository".into(),
            ));
        }
        Ok(Self {
            repository,
            workspace_root,
        })
    }

    /// Allocate a detached worktree pinned to a frozen commit for one Attempt.
    pub fn allocate(
        &self,
        attempt_id: &str,
        frozen_base: &str,
    ) -> Result<AttemptWorkspace, WorkspaceError> {
        let path = self.validate_attempt_path(attempt_id)?;
        let base_commit = resolve_commit(&self.repository, frozen_base)?;
        let _lock = acquire_workspace_lock(&self.workspace_root)?;
        self.allocate_locked(attempt_id, &path, &base_commit)
    }

    /// Allocate a verifier worktree, first clearing any stale directory and
    /// exact Git registration left at this attempt's workspace path by an
    /// interrupted verification. Only the validated `attempt_id` path inside
    /// this allocator's workspace root is removed. Fails closed unless both
    /// the directory and the Git registration are confirmed absent before
    /// allocation.
    pub fn allocate_recovering(
        &self,
        attempt_id: &str,
        frozen_base: &str,
    ) -> Result<AttemptWorkspace, WorkspaceError> {
        let path = self.validate_attempt_path(attempt_id)?;
        let base_commit = resolve_commit(&self.repository, frozen_base)?;
        let _lock = acquire_workspace_lock(&self.workspace_root)?;
        self.clear_stale_worktree(attempt_id, &path)?;
        self.allocate_locked(attempt_id, &path, &base_commit)
    }

    fn validate_attempt_path(&self, attempt_id: &str) -> Result<PathBuf, WorkspaceError> {
        validate_attempt_id(attempt_id)?;
        let path = self.workspace_root.join(attempt_id);
        if path.parent() != Some(self.workspace_root.as_path()) {
            return Err(WorkspaceError::Invalid(format!(
                "attempt workspace path is outside the workspace root: {attempt_id}"
            )));
        }
        reject_symlink_components(&path)?;
        Ok(path)
    }

    fn clear_stale_worktree(&self, attempt_id: &str, path: &Path) -> Result<(), WorkspaceError> {
        let metadata = match fs::symlink_metadata(path) {
            Ok(metadata) => Some(metadata),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => None,
            Err(error) => return Err(error.into()),
        };
        if let Some(metadata) = metadata.as_ref()
            && (metadata.file_type().is_symlink() || !metadata.is_dir())
        {
            return Err(WorkspaceError::Cleanup(format!(
                "stale verifier workspace path is not a real directory: {}",
                path.display()
            )));
        }
        let registered = self.verifier_worktree_registered(attempt_id, path)?;
        if metadata.is_none() && !registered {
            return Ok(());
        }
        // Target only the exact registered worktree path. A missing path is
        // tolerated here; the final confirmation below decides success.
        let _ = git(
            &self.repository,
            [
                OsStr::new("worktree"),
                OsStr::new("remove"),
                OsStr::new("--force"),
                path.as_os_str(),
            ],
        );
        match fs::symlink_metadata(path) {
            Ok(metadata) if metadata.file_type().is_symlink() || !metadata.is_dir() => {
                return Err(WorkspaceError::Cleanup(format!(
                    "stale verifier workspace path is not a real directory: {}",
                    path.display()
                )));
            }
            Ok(_) => {
                if let Err(error) = fs::remove_dir_all(path)
                    && error.kind() != std::io::ErrorKind::NotFound
                {
                    return Err(WorkspaceError::Cleanup(format!(
                        "stale verifier workspace directory could not be removed at {}: {error}",
                        path.display()
                    )));
                }
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => return Err(error.into()),
        }
        if self.verifier_worktree_registered(attempt_id, path)? {
            // Only reached when targeted removal could not drop the exact
            // registration (for example a legacy Git command with a missing
            // directory). Prune drops only registrations whose directories no
            // longer exist; live sibling worktrees stay untouched.
            let prune = git(
                &self.repository,
                [
                    OsStr::new("worktree"),
                    OsStr::new("prune"),
                    OsStr::new("--expire"),
                    OsStr::new("now"),
                ],
            );
            if let Err(error) = prune {
                return Err(WorkspaceError::Cleanup(format!(
                    "stale verifier worktree registration could not be pruned for {}: {error}",
                    path.display()
                )));
            }
        }
        if fs::symlink_metadata(path).is_ok() {
            return Err(WorkspaceError::Cleanup(format!(
                "stale verifier workspace directory remains after cleanup: {}",
                path.display()
            )));
        }
        if self.verifier_worktree_registered(attempt_id, path)? {
            return Err(WorkspaceError::Cleanup(format!(
                "stale verifier worktree registration remains after cleanup: {}",
                path.display()
            )));
        }
        Ok(())
    }

    fn verifier_worktree_registered(
        &self,
        attempt_id: &str,
        path: &Path,
    ) -> Result<bool, WorkspaceError> {
        worktree_registered(&self.repository, path).map_err(|error| {
            WorkspaceError::Cleanup(format!(
                "verifier worktree registration could not be confirmed for {attempt_id}: {error}"
            ))
        })
    }

    fn allocate_locked(
        &self,
        attempt_id: &str,
        path: &Path,
        base_commit: &str,
    ) -> Result<AttemptWorkspace, WorkspaceError> {
        if path.exists() || fs::symlink_metadata(path).is_ok() {
            return Err(WorkspaceError::Invalid(format!(
                "attempt workspace already exists: {attempt_id}"
            )));
        }
        if let Err(error) = git(
            &self.repository,
            [
                OsStr::new("worktree"),
                OsStr::new("add"),
                OsStr::new("--detach"),
                path.as_os_str(),
                OsStr::new(base_commit),
            ],
        ) {
            // Git can create a worktree before reporting a later failure.
            let cleanup = git(
                &self.repository,
                [
                    OsStr::new("worktree"),
                    OsStr::new("remove"),
                    OsStr::new("--force"),
                    path.as_os_str(),
                ],
            );
            let _ = fs::remove_dir_all(path);
            if cleanup.is_err()
                || fs::symlink_metadata(path).is_ok()
                || worktree_registered(&self.repository, path)?
            {
                return Err(WorkspaceError::Cleanup(format!(
                    "allocation failed ({error}); partial worktree cleanup could not be confirmed"
                )));
            }
            return Err(error);
        }
        Ok(AttemptWorkspace {
            repository: self.repository.clone(),
            path: path.to_owned(),
            attempt_id: attempt_id.into(),
            base_commit: base_commit.to_owned(),
            cleaned: false,
        })
    }
}

const WORKSPACE_LOCK_FILE: &str = ".factory-workspace.lock";

struct WorkspaceLockGuard {
    #[cfg(unix)]
    _file: fs::File,
    #[cfg(not(unix))]
    _guard: std::sync::MutexGuard<'static, ()>,
}

#[cfg(unix)]
fn acquire_workspace_lock(workspace_root: &Path) -> Result<WorkspaceLockGuard, WorkspaceError> {
    use std::os::fd::AsRawFd;
    use std::os::unix::fs::OpenOptionsExt;

    let lock_path = workspace_root.join(WORKSPACE_LOCK_FILE);
    if let Ok(metadata) = fs::symlink_metadata(&lock_path)
        && metadata.file_type().is_symlink()
    {
        return Err(WorkspaceError::Invalid(format!(
            "workspace lock path is a symlink: {}",
            lock_path.display()
        )));
    }
    let file = fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .mode(0o600)
        .custom_flags(libc::O_NOFOLLOW | libc::O_CLOEXEC)
        .open(&lock_path)?;
    loop {
        // SAFETY: `file` is a valid open descriptor and flock is thread-safe.
        let result = unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX) };
        if result == 0 {
            break;
        }
        let error = std::io::Error::last_os_error();
        if error.kind() == std::io::ErrorKind::Interrupted {
            continue;
        }
        return Err(WorkspaceError::Io(error));
    }
    Ok(WorkspaceLockGuard { _file: file })
}

#[cfg(not(unix))]
fn acquire_workspace_lock(workspace_root: &Path) -> Result<WorkspaceLockGuard, WorkspaceError> {
    let _ = workspace_root;
    static LOCK: std::sync::OnceLock<std::sync::Mutex<()>> = std::sync::OnceLock::new();
    let guard = LOCK
        .get_or_init(|| std::sync::Mutex::new(()))
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    Ok(WorkspaceLockGuard { _guard: guard })
}

impl AttemptWorkspace {
    /// Reopen a durable worktree after a Supervisor restart or a retried
    /// Attempt. The path and Git registration are revalidated; the caller must
    /// still compare the persisted device/inode identity.
    pub fn open(
        repository: &Path,
        path: PathBuf,
        attempt_id: String,
        base_commit: String,
    ) -> Result<Self, WorkspaceError> {
        validate_attempt_id(&attempt_id)?;
        let repository = repository.canonicalize()?;
        if !repository.is_dir() {
            return Err(WorkspaceError::Invalid(
                "registered repository is not a directory".into(),
            ));
        }
        if !is_object_id(&base_commit) {
            return Err(WorkspaceError::Invalid(
                "frozen base must be a full Git object ID".into(),
            ));
        }
        let canonical = path.canonicalize()?;
        if canonical != path {
            return Err(WorkspaceError::Invalid(
                "stored worktree path is not canonical".into(),
            ));
        }
        let top = String::from_utf8(
            git(
                &canonical,
                [OsStr::new("rev-parse"), OsStr::new("--show-toplevel")],
            )?
            .stdout,
        )
        .map_err(|error| WorkspaceError::Invalid(format!("non-UTF-8 worktree root: {error}")))?;
        let top = PathBuf::from(top.trim_end_matches('\n'));
        if top.canonicalize()? != canonical {
            return Err(WorkspaceError::Invalid(
                "stored worktree is not a Git worktree root".into(),
            ));
        }
        if !worktree_registered(&repository, &canonical)? {
            return Err(WorkspaceError::Invalid(
                "stored worktree is not registered with the repository".into(),
            ));
        }
        Ok(Self {
            repository,
            path: canonical,
            attempt_id,
            base_commit: base_commit.to_lowercase(),
            cleaned: false,
        })
    }
    pub fn path(&self) -> &Path {
        &self.path
    }
    pub fn attempt_id(&self) -> &str {
        &self.attempt_id
    }
    pub fn base_commit(&self) -> &str {
        &self.base_commit
    }
    pub fn repository_path(&self) -> &Path {
        &self.repository
    }
    /// Device and inode of the opened worktree directory. Callers persist this
    /// identity and re-check it before any host-side mutation.
    pub fn identity(&self) -> Result<(u64, u64), WorkspaceError> {
        let metadata = fs::symlink_metadata(&self.path)?;
        if metadata.file_type().is_symlink() || !metadata.is_dir() {
            return Err(WorkspaceError::Invalid(
                "attempt workspace is not a real directory".into(),
            ));
        }
        file_identity(&metadata)
    }
    pub fn verify_identity(&self, expected: (u64, u64)) -> Result<(), WorkspaceError> {
        if self.identity()? != expected {
            return Err(WorkspaceError::Invalid(
                "attempt workspace identity changed".into(),
            ));
        }
        Ok(())
    }
    /// Reset a reused worktree to the frozen base and remove untracked state.
    pub fn reset_to_base(&self) -> Result<(), WorkspaceError> {
        self.verify_usable()?;
        git(
            &self.path,
            [
                OsStr::new("reset"),
                OsStr::new("--hard"),
                OsStr::new(&self.base_commit),
            ],
        )?;
        git(&self.path, [OsStr::new("clean"), OsStr::new("-ffdx")])?;
        Ok(())
    }
    /// Replace the worktree's non-Git contents with a validated staging tree.
    /// The staging tree must be on the same filesystem as the worktree.
    pub fn replace_contents(&self, staging: &Path) -> Result<(), WorkspaceError> {
        self.verify_usable()?;
        let staging = staging.canonicalize()?;
        if staging.parent() != Some(self.path.parent().unwrap_or(Path::new("/"))) {
            return Err(WorkspaceError::Invalid(
                "staging directory must be adjacent to the worktree".into(),
            ));
        }
        for entry in fs::read_dir(&self.path)? {
            let entry = entry?;
            let name = entry.file_name();
            if name == ".git" {
                continue;
            }
            let metadata = fs::symlink_metadata(entry.path())?;
            if metadata.file_type().is_symlink() || metadata.is_file() {
                fs::remove_file(entry.path())?;
            } else if metadata.is_dir() {
                fs::remove_dir_all(entry.path())?;
            } else {
                return Err(WorkspaceError::Invalid(
                    "worktree contains a special file".into(),
                ));
            }
        }
        let mut entries: Vec<_> = fs::read_dir(&staging)?.collect::<Result<_, _>>()?;
        entries.sort_by_key(|entry| entry.file_name());
        for entry in entries {
            let name = entry.file_name();
            if name == ".git" {
                return Err(WorkspaceError::Invalid(
                    "staging tree contains Git metadata".into(),
                ));
            }
            fs::rename(entry.path(), self.path.join(name))?;
        }
        fs::remove_dir(&staging)?;
        Ok(())
    }
    /// Commit every staged and untracked change with fixed identity and dates,
    /// then return the exact candidate revision.
    /// Discard tracked and untracked changes outside the authorized path
    /// scope. Frozen checks are validation commands, not candidate edits; a
    /// build tool that rewrites a lockfile must not contaminate the candidate.
    /// Ignored build artifacts are left untouched.
    pub fn discard_changes_outside(
        &self,
        allowed_paths: &[String],
    ) -> Result<usize, WorkspaceError> {
        self.verify_usable()?;
        if allowed_paths.is_empty() {
            return Err(WorkspaceError::Invalid(
                "discarding changes requires an allowed path scope".into(),
            ));
        }
        let mut discarded = 0usize;
        let tracked = git(
            &self.path,
            [
                OsStr::new("diff"),
                OsStr::new("--name-only"),
                OsStr::new("-z"),
                OsStr::new("HEAD"),
            ],
        )?;
        for path in String::from_utf8_lossy(&tracked.stdout)
            .split('\0')
            .filter(|path| !path.is_empty())
        {
            if path_covered(path, allowed_paths) || !is_safe_repository_path(path) {
                continue;
            }
            if git(
                &self.path,
                [
                    OsStr::new("checkout"),
                    OsStr::new("HEAD"),
                    OsStr::new("--"),
                    OsStr::new(path),
                ],
            )
            .is_err()
            {
                remove_worktree_path(&self.path.join(path))?;
            }
            discarded += 1;
        }
        let untracked = git(
            &self.path,
            [
                OsStr::new("ls-files"),
                OsStr::new("--others"),
                OsStr::new("--exclude-standard"),
                OsStr::new("-z"),
            ],
        )?;
        for path in String::from_utf8_lossy(&untracked.stdout)
            .split('\0')
            .filter(|path| !path.is_empty())
        {
            if path_covered(path, allowed_paths) || !is_safe_repository_path(path) {
                continue;
            }
            remove_worktree_path(&self.path.join(path))?;
            discarded += 1;
        }
        if discarded > 0 {
            self.verify_usable()?;
        }
        Ok(discarded)
    }

    pub fn commit_all(&self, message: &str) -> Result<CandidateRevision, WorkspaceError> {
        self.verify_usable()?;
        let changes = git(
            &self.path,
            [
                OsStr::new("status"),
                OsStr::new("--porcelain=v1"),
                OsStr::new("--untracked-files=all"),
            ],
        )?;
        if changes.stdout.is_empty() {
            return Err(WorkspaceError::Invalid(
                "candidate worktree has no changes to commit".into(),
            ));
        }
        git(&self.path, [OsStr::new("add"), OsStr::new("-A")])?;
        let arguments = vec![
            "-c".to_owned(),
            "user.name=Factory Sandbox Supervisor".to_owned(),
            "-c".to_owned(),
            "user.email=factory-supervisor@example.invalid".to_owned(),
            "-c".to_owned(),
            "commit.gpgsign=false".to_owned(),
            "commit".to_owned(),
            "-qm".to_owned(),
            message.to_owned(),
        ];
        git_with_dates(&self.path, &arguments)?;
        self.candidate_revision()
    }
    fn verify_usable(&self) -> Result<(), WorkspaceError> {
        if self.cleaned || !self.path.is_dir() {
            return Err(WorkspaceError::Invalid(
                "attempt workspace is unavailable".into(),
            ));
        }
        Ok(())
    }

    /// Return the clean committed HEAD only when it is a single commit directly
    /// based on the frozen base. Unrelated, merge, and unchanged revisions are
    /// not CandidateRevisions.
    pub fn candidate_revision(&self) -> Result<CandidateRevision, WorkspaceError> {
        self.verify_usable()?;
        let status = git(
            &self.path,
            [
                OsStr::new("status"),
                OsStr::new("--porcelain=v1"),
                OsStr::new("--untracked-files=all"),
            ],
        )?;
        if !status.stdout.is_empty() {
            return Err(WorkspaceError::Invalid(
                "candidate worktree has uncommitted or untracked changes".into(),
            ));
        }
        let data = git(
            &self.path,
            [
                OsStr::new("show"),
                OsStr::new("-s"),
                OsStr::new("--format=%H%n%T"),
                OsStr::new("HEAD"),
            ],
        )?;
        let output = String::from_utf8_lossy(&data.stdout).into_owned();
        let mut lines = output.lines().map(str::to_owned);
        let commit_sha = lines
            .next()
            .ok_or_else(|| WorkspaceError::Invalid("Git returned no candidate commit".into()))?;
        let tree_sha = lines
            .next()
            .ok_or_else(|| WorkspaceError::Invalid("Git returned no candidate tree".into()))?;
        if !is_object_id(&commit_sha) || !is_object_id(&tree_sha) {
            return Err(WorkspaceError::Invalid(
                "Git returned malformed candidate identity".into(),
            ));
        }
        if commit_sha.eq_ignore_ascii_case(&self.base_commit) {
            return Err(WorkspaceError::Invalid(
                "candidate contains no committed change from the frozen base".into(),
            ));
        }
        let ancestry = git(
            &self.path,
            [
                OsStr::new("rev-list"),
                OsStr::new("--parents"),
                OsStr::new("-n"),
                OsStr::new("1"),
                OsStr::new("HEAD"),
            ],
        )?;
        let ancestry = String::from_utf8(ancestry.stdout).map_err(|error| {
            WorkspaceError::Invalid(format!(
                "Git returned non-UTF-8 candidate ancestry: {error}"
            ))
        })?;
        let mut ids = ancestry.split_whitespace();
        let resolved_commit = ids.next().unwrap_or_default();
        let parent = ids.next();
        if !resolved_commit.eq_ignore_ascii_case(&commit_sha)
            || parent.is_none_or(|parent| !parent.eq_ignore_ascii_case(&self.base_commit))
            || ids.next().is_some()
        {
            return Err(WorkspaceError::Invalid(
                "candidate must be a single commit whose only parent is the frozen base".into(),
            ));
        }
        Ok(CandidateRevision {
            commit_sha,
            tree_sha,
        })
    }

    /// Remove the worktree and its Git registration. Errors are returned so
    /// callers can persist cleanup failures and retry using the same handle.
    pub fn cleanup(&mut self) -> Result<(), WorkspaceError> {
        if !self.cleaned {
            let out = git(
                &self.repository,
                [
                    OsStr::new("worktree"),
                    OsStr::new("remove"),
                    OsStr::new("--force"),
                    self.path.as_os_str(),
                ],
            );
            if let Err(error) = out {
                return Err(WorkspaceError::Cleanup(error.to_string()));
            }
            if self.path.exists() || fs::symlink_metadata(&self.path).is_ok() {
                return Err(WorkspaceError::Cleanup(format!(
                    "Git reported removal but path still exists: {}",
                    self.path.display()
                )));
            }
            if worktree_registered(&self.repository, &self.path)? {
                return Err(WorkspaceError::Cleanup(format!(
                    "Git worktree registration remains for {}",
                    self.path.display()
                )));
            }
            self.cleaned = true;
        }
        Ok(())
    }
}

fn worktree_registered(repo: &Path, path: &Path) -> Result<bool, WorkspaceError> {
    let out = git(
        repo,
        [
            OsStr::new("worktree"),
            OsStr::new("list"),
            OsStr::new("--porcelain"),
        ],
    )?;
    let expected = format!("worktree {}", path.display());
    Ok(String::from_utf8_lossy(&out.stdout)
        .lines()
        .any(|line| line == expected))
}

fn resolve_commit(repo: &Path, value: &str) -> Result<String, WorkspaceError> {
    if !is_object_id(value) {
        return Err(WorkspaceError::Invalid(
            "frozen base must be a full Git object ID".into(),
        ));
    }
    let expression = format!("{value}^{{commit}}");
    let out = git(
        repo,
        [
            OsStr::new("rev-parse"),
            OsStr::new("--verify"),
            OsStr::new(&expression),
        ],
    )?;
    let output = String::from_utf8(out.stdout).map_err(|error| {
        WorkspaceError::Invalid(format!("Git returned a non-UTF-8 frozen base ID: {error}"))
    })?;
    let commit = output.strip_suffix('\n').unwrap_or(&output);
    if !is_object_id(commit) {
        return Err(WorkspaceError::Invalid(
            "frozen base did not resolve to a commit".into(),
        ));
    }
    if !commit.eq_ignore_ascii_case(value) {
        return Err(WorkspaceError::Invalid(
            "frozen base object ID is not the exact commit ID (tag peeling is not allowed)".into(),
        ));
    }
    Ok(commit.to_owned())
}

fn git<I, S>(cwd: &Path, args: I) -> Result<Output, WorkspaceError>
where
    I: IntoIterator<Item = S>,
    S: AsRef<OsStr>,
{
    let args: Vec<_> = args.into_iter().map(|s| s.as_ref().to_owned()).collect();
    let display = args
        .iter()
        .map(|a| a.to_string_lossy())
        .collect::<Vec<_>>()
        .join(" ");
    let mut command = hardened_git();
    command
        .args([
            "-c",
            "core.hooksPath=/dev/null",
            "-c",
            "core.fsmonitor=false",
            "-c",
            "commit.gpgsign=false",
        ])
        .args(&args)
        .current_dir(cwd);
    let output = command.output()?;
    if !output.status.success() {
        return Err(WorkspaceError::Git {
            command: display,
            stderr: String::from_utf8_lossy(&output.stderr).trim().into(),
        });
    }
    Ok(output)
}

pub fn path_covered(path: &str, allowed: &[String]) -> bool {
    allowed.iter().any(|candidate| {
        candidate == "." || path == candidate || path.starts_with(&format!("{candidate}/"))
    })
}

pub fn is_safe_repository_path(path: &str) -> bool {
    !path.is_empty()
        && path.len() <= 1_000
        && !path.starts_with('/')
        && !path.ends_with('/')
        && !path.contains('\\')
        && !path.contains('\0')
        && path != ".git"
        && !path.starts_with(".git/")
        && path
            .split('/')
            .all(|component| !component.is_empty() && component != ".." && component != ".")
}

/// Whether `ancestor` is an ancestor of (or equal to) `descendant` in the
/// registered repository. Used to refuse a repair base that is not on the
/// candidate lineage.
pub fn is_ancestor(
    repository: &Path,
    ancestor: &str,
    descendant: &str,
) -> Result<bool, WorkspaceError> {
    if !is_object_id(ancestor) || !is_object_id(descendant) {
        return Err(WorkspaceError::Invalid(
            "ancestry requires full Git object IDs".into(),
        ));
    }
    let repository = repository.canonicalize()?;
    let output = hardened_git()
        .args(["merge-base", "--is-ancestor", ancestor, descendant])
        .current_dir(&repository)
        .output()?;
    match output.status.code() {
        Some(0) => Ok(true),
        Some(1) => Ok(false),
        _ => Err(WorkspaceError::Git {
            command: format!("git merge-base --is-ancestor {ancestor} {descendant}"),
            stderr: String::from_utf8_lossy(&output.stderr).trim().into(),
        }),
    }
}

fn hardened_git() -> Command {
    let mut command = Command::new("git");
    command
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_NO_REPLACE_OBJECTS", "1")
        .env("GIT_GRAFT_FILE", "/dev/null")
        .env("GIT_TERMINAL_PROMPT", "0")
        .env_remove("GIT_DIR")
        .env_remove("GIT_WORK_TREE")
        .env_remove("GIT_INDEX_FILE");
    command
}

fn remove_worktree_path(path: &Path) -> Result<(), WorkspaceError> {
    match fs::symlink_metadata(path) {
        Ok(metadata) if metadata.file_type().is_symlink() || metadata.is_file() => {
            fs::remove_file(path)?;
        }
        Ok(metadata) if metadata.is_dir() => {
            fs::remove_dir_all(path)?;
        }
        Ok(_) => {
            return Err(WorkspaceError::Invalid(
                "worktree contains a special file".into(),
            ));
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(error) => return Err(error.into()),
    }
    Ok(())
}

fn is_object_id(value: &str) -> bool {
    matches!(value.len(), 40 | 64) && value.bytes().all(|b| b.is_ascii_hexdigit())
}

fn file_identity(metadata: &fs::Metadata) -> Result<(u64, u64), WorkspaceError> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        Ok((metadata.dev(), metadata.ino()))
    }
    #[cfg(not(unix))]
    {
        let _ = metadata;
        Err(WorkspaceError::Invalid(
            "workspace identity requires Unix metadata".into(),
        ))
    }
}

fn validate_attempt_id(value: &str) -> Result<(), WorkspaceError> {
    if value.is_empty()
        || value.len() > 128
        || !value
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
    {
        return Err(WorkspaceError::Invalid(
            "attempt ID must contain only ASCII letters, digits, '-' or '_'".into(),
        ));
    }
    Ok(())
}

fn absolute_path(path: &Path) -> Result<PathBuf, WorkspaceError> {
    if path.is_absolute() {
        Ok(path.to_owned())
    } else {
        Ok(std::env::current_dir()?.join(path))
    }
}

fn reject_symlink_components(path: &Path) -> Result<(), WorkspaceError> {
    let mut current = PathBuf::new();
    for component in path.components() {
        match component {
            Component::Prefix(_) | Component::RootDir => current.push(component.as_os_str()),
            Component::CurDir => {}
            Component::ParentDir => {
                current.push("..");
            }
            Component::Normal(part) => current.push(part),
        }
        if let Ok(metadata) = fs::symlink_metadata(&current)
            && metadata.file_type().is_symlink()
        {
            return Err(WorkspaceError::Invalid(format!(
                "workspace path contains symlink component: {}",
                current.display()
            )));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        path::PathBuf,
        time::{SystemTime, UNIX_EPOCH},
    };

    use uuid::Uuid;

    struct TempRepo(PathBuf);
    impl TempRepo {
        fn new() -> Self {
            let nonce = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos();
            let path = std::env::temp_dir().join(format!(
                "factory-workspace-test-{}-{nonce}",
                std::process::id()
            ));
            Self::new_at(path)
        }
        fn new_at(path: PathBuf) -> Self {
            fs::create_dir_all(&path).unwrap();
            git(&path, ["init", "-q"]).unwrap();
            git(
                &path,
                ["config", "user.email", "factory-test@example.invalid"],
            )
            .unwrap();
            git(&path, ["config", "user.name", "Factory Test"]).unwrap();
            fs::write(path.join("seed.txt"), "base\n").unwrap();
            git(&path, ["add", "seed.txt"]).unwrap();
            git(&path, ["commit", "-qm", "base"]).unwrap();
            Self(path)
        }
        fn head(&self) -> String {
            String::from_utf8(git(&self.0, ["rev-parse", "HEAD"]).unwrap().stdout)
                .unwrap()
                .trim()
                .into()
        }
    }
    impl Drop for TempRepo {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn ancestry_accepts_only_lineage_commits() {
        let repo = TempRepo::new();
        let base = repo.head();
        fs::write(repo.0.join("next.txt"), "next\n").unwrap();
        git(&repo.0, ["add", "next.txt"]).unwrap();
        git(&repo.0, ["commit", "-qm", "next"]).unwrap();
        let next = repo.head();
        assert!(is_ancestor(&repo.0, &base, &next).unwrap());
        assert!(!is_ancestor(&repo.0, &next, &base).unwrap());
    }

    #[test]
    fn candidate_paths_exposes_unchanged_source_context() {
        let repo = TempRepo::new();
        fs::create_dir_all(repo.0.join("src")).unwrap();
        fs::write(
            repo.0.join("src/lib.rs"),
            "pub fn present() -> bool { true }\n",
        )
        .unwrap();
        git(&repo.0, ["add", "src/lib.rs"]).unwrap();
        git(&repo.0, ["commit", "-qm", "source"]).unwrap();
        let head = repo.head();
        let paths = candidate_paths(&repo.0, &head, "src", 10).unwrap();
        assert_eq!(paths, vec!["src/lib.rs"]);
        let content = candidate_file(&repo.0, &head, "src/lib.rs", 1024)
            .unwrap()
            .unwrap();
        assert!(content.contains("pub fn present"));
    }

    #[test]
    fn allocates_frozen_worktree_and_extracts_candidate_identity_after_commit() {
        let repo = TempRepo::new();
        let root = std::env::temp_dir().join(format!("factory-attempts-{}", repo.head()));
        let _ = fs::remove_dir_all(&root);
        let allocator = WorkspaceAllocator::new(&repo.0, &root).unwrap();
        let mut attempt = allocator.allocate("attempt_1", &repo.head()).unwrap();
        assert_eq!(attempt.base_commit(), repo.head());
        assert_eq!(
            fs::read_to_string(attempt.path().join("seed.txt")).unwrap(),
            "base\n"
        );
        fs::write(attempt.path().join("seed.txt"), "candidate\n").unwrap();
        assert!(
            attempt.candidate_revision().is_err(),
            "dirty workspace must not be candidate"
        );
        git(attempt.path(), ["add", "seed.txt"]).unwrap();
        git(attempt.path(), ["commit", "-qm", "candidate"]).unwrap();
        let candidate = attempt.candidate_revision().unwrap();
        assert_ne!(candidate.commit_sha, repo.head());
        assert!(is_object_id(&candidate.tree_sha));
        attempt.cleanup().unwrap();
        assert!(!root.join("attempt_1").exists());
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn rejects_path_traversal_symlinks_and_non_commit_ids() {
        let repo = TempRepo::new();
        let parent = std::env::temp_dir().join(format!("factory-symlink-{}", repo.head()));
        let _ = fs::remove_dir_all(&parent);
        fs::create_dir_all(&parent).unwrap();
        let target = parent.join("target");
        fs::create_dir(&target).unwrap();
        let link = parent.join("link");
        #[cfg(unix)]
        std::os::unix::fs::symlink(&target, &link).unwrap();
        #[cfg(windows)]
        std::os::windows::fs::symlink_dir(&target, &link).unwrap();
        assert!(WorkspaceAllocator::new(&repo.0, link.join("worktrees")).is_err());
        let allocator = WorkspaceAllocator::new(&repo.0, parent.join("safe")).unwrap();
        assert!(allocator.allocate("../escape", &repo.head()).is_err());
        assert!(allocator.allocate("valid", "main").is_err());
        let _ = fs::remove_dir_all(parent);
    }

    #[test]
    fn accepts_registered_repository_path_ending_in_space() {
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let repo = TempRepo::new_at(
            std::env::temp_dir().join(format!("factory-workspace-trailing-space-{nonce} ")),
        );
        let root = std::env::temp_dir().join(format!("factory-space-attempts-{nonce}"));
        let allocator = WorkspaceAllocator::new(&repo.0, &root).unwrap();
        let mut attempt = allocator.allocate("space_path", &repo.head()).unwrap();
        assert_eq!(
            fs::read_to_string(attempt.path().join("seed.txt")).unwrap(),
            "base\n"
        );
        attempt.cleanup().unwrap();
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn verifies_candidate_object_parent_and_tree_identity() {
        let repo = TempRepo::new();
        let base = repo.head();
        let allocator = WorkspaceAllocator::new(
            &repo.0,
            std::env::temp_dir().join(format!("factory-verify-root-{}", Uuid::new_v4())),
        )
        .unwrap();
        let mut attempt = allocator.allocate("attempt_verify", &base).unwrap();
        fs::write(attempt.path().join("seed.txt"), "candidate\n").unwrap();
        git(attempt.path(), ["add", "seed.txt"]).unwrap();
        git(attempt.path(), ["commit", "-qm", "candidate"]).unwrap();
        let candidate = attempt.candidate_revision().unwrap();
        let verified =
            verify_candidate_commit(&repo.0, &base, &candidate.commit_sha, &candidate.tree_sha)
                .unwrap();
        assert_eq!(verified.commit_sha, candidate.commit_sha);
        assert_eq!(verified.tree_sha, candidate.tree_sha);
        assert_eq!(verified.parent_sha, base);
        assert!(
            verify_candidate_commit(&repo.0, &base, &candidate.commit_sha, &"0".repeat(40))
                .is_err()
        );
        assert!(verify_candidate_commit(&repo.0, &base, &base, &candidate.tree_sha).is_err());
        attempt.cleanup().unwrap();
    }

    #[test]
    fn content_digest_diff_and_diff_stat_describe_the_exact_candidate() {
        let repo = TempRepo::new();
        let base = repo.head();
        let allocator = WorkspaceAllocator::new(
            &repo.0,
            std::env::temp_dir().join(format!("factory-diff-root-{}", Uuid::new_v4())),
        )
        .unwrap();
        let mut attempt = allocator.allocate("attempt_diff", &base).unwrap();
        fs::write(attempt.path().join("seed.txt"), "candidate\n").unwrap();
        git(attempt.path(), ["add", "seed.txt"]).unwrap();
        git(attempt.path(), ["commit", "-qm", "candidate"]).unwrap();
        let candidate = attempt.candidate_revision().unwrap();
        let digest = content_digest(&repo.0, &candidate.commit_sha).unwrap();
        assert_eq!(digest.len(), 64);
        assert!(digest.bytes().all(|byte| byte.is_ascii_hexdigit()));
        assert_eq!(
            digest,
            content_digest(&repo.0, &candidate.commit_sha).unwrap()
        );
        let (candidate_diff, diff_bytes) = diff(&repo.0, &base, &candidate.commit_sha).unwrap();
        assert_eq!(diff_bytes, candidate_diff.len());
        assert!(candidate_diff.contains("+candidate"));
        assert_eq!(added_lines(&candidate_diff), vec!["candidate"]);
        assert!(
            diff_stat(&repo.0, &base, &candidate.commit_sha)
                .unwrap()
                .contains("file changed")
        );
        assert!(diff(&repo.0, &base, "not-an-object-id").is_err());
        attempt.cleanup().unwrap();
    }

    #[test]
    fn deterministic_integration_merges_independent_candidates_and_records_lineage() {
        let repo = TempRepo::new();
        let base = repo.head();
        let root = std::env::temp_dir().join(format!("factory-integration-{}", Uuid::new_v4()));
        let allocator = WorkspaceAllocator::new(&repo.0, &root).unwrap();
        let mut first = allocator.allocate("unit_a", &base).unwrap();
        fs::write(first.path().join("a.txt"), "a\n").unwrap();
        git(first.path(), ["add", "a.txt"]).unwrap();
        git(first.path(), ["commit", "-qm", "unit a"]).unwrap();
        let a = first.candidate_revision().unwrap();
        let mut second = allocator.allocate("unit_b", &base).unwrap();
        fs::write(second.path().join("b.txt"), "b\n").unwrap();
        git(second.path(), ["add", "b.txt"]).unwrap();
        git(second.path(), ["commit", "-qm", "unit b"]).unwrap();
        let b = second.candidate_revision().unwrap();
        first.cleanup().unwrap();
        second.cleanup().unwrap();

        let integrated = integrate_candidates(
            &repo.0,
            &base,
            &[b.commit_sha.clone(), a.commit_sha.clone()],
            &root,
        )
        .unwrap();
        assert_eq!(integrated.parent_shas.len(), 3);
        assert_eq!(integrated.parent_shas[0], base);
        assert!(integrated.parent_shas.contains(&a.commit_sha));
        assert!(integrated.parent_shas.contains(&b.commit_sha));
        let verified = verify_integrated_candidate(
            &repo.0,
            &base,
            &integrated.commit_sha,
            &integrated.tree_sha,
            &[a.commit_sha.clone(), b.commit_sha.clone()],
        )
        .unwrap();
        assert_eq!(verified, integrated);
        let again = integrate_candidates(
            &repo.0,
            &base,
            &[a.commit_sha.clone(), b.commit_sha.clone()],
            &root,
        )
        .unwrap();
        assert_eq!(again.commit_sha, integrated.commit_sha);
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn deterministic_integration_reports_conflict_and_cleans_up() {
        let repo = TempRepo::new();
        let base = repo.head();
        let root =
            std::env::temp_dir().join(format!("factory-integration-conflict-{}", Uuid::new_v4()));
        let allocator = WorkspaceAllocator::new(&repo.0, &root).unwrap();
        let mut first = allocator.allocate("conflict_a", &base).unwrap();
        fs::write(first.path().join("seed.txt"), "a\n").unwrap();
        git(first.path(), ["add", "seed.txt"]).unwrap();
        git(first.path(), ["commit", "-qm", "unit a"]).unwrap();
        let a = first.candidate_revision().unwrap();
        let mut second = allocator.allocate("conflict_b", &base).unwrap();
        fs::write(second.path().join("seed.txt"), "b\n").unwrap();
        git(second.path(), ["add", "seed.txt"]).unwrap();
        git(second.path(), ["commit", "-qm", "unit b"]).unwrap();
        let b = second.candidate_revision().unwrap();
        first.cleanup().unwrap();
        second.cleanup().unwrap();
        let result = integrate_candidates(&repo.0, &base, &[a.commit_sha, b.commit_sha], &root);
        assert!(matches!(result, Err(WorkspaceError::Conflict(_))));
        let status = git(&repo.0, ["status", "--porcelain"]).unwrap();
        assert!(status.stdout.is_empty());
        let worktrees = git(&repo.0, ["worktree", "list", "--porcelain"]).unwrap();
        assert_eq!(
            String::from_utf8(worktrees.stdout)
                .unwrap()
                .lines()
                .filter(|line| line.starts_with("worktree "))
                .count(),
            1
        );
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn root_path_scope_covers_the_whole_repository() {
        assert!(path_covered("web/index.html", &[".".to_string()]));
        assert!(path_covered("native/src/lib.rs", &[".".to_string()]));
        assert!(path_covered("web", &[".".to_string()]));
    }

    #[test]
    fn changed_paths_are_safe_and_scope_coverage_is_exact() {
        let repo = TempRepo::new();
        let base = repo.head();
        let root = std::env::temp_dir().join(format!("factory-paths-{}", Uuid::new_v4()));
        let allocator = WorkspaceAllocator::new(&repo.0, &root).unwrap();
        let mut workspace = allocator.allocate("paths", &base).unwrap();
        fs::create_dir_all(workspace.path().join("src")).unwrap();
        fs::write(workspace.path().join("src/file.txt"), "content\n").unwrap();
        git(workspace.path(), ["add", "src/file.txt"]).unwrap();
        git(workspace.path(), ["commit", "-qm", "candidate"]).unwrap();
        let candidate = workspace.candidate_revision().unwrap();
        let paths = changed_paths(&repo.0, &base, &candidate.commit_sha).unwrap();
        assert_eq!(paths, vec!["src/file.txt".to_string()]);
        assert!(path_covered("src/file.txt", &["src".to_string()]));
        assert!(!path_covered("docs/file.txt", &["src".to_string()]));
        assert!(!path_covered("srcx/file.txt", &["src".to_string()]));
        workspace.cleanup().unwrap();
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn replaces_worktree_contents_and_commits_fixed_candidate() {
        let repo = TempRepo::new();
        let base = repo.head();
        let root = std::env::temp_dir().join(format!("factory-replace-{}", Uuid::new_v4()));
        let allocator = WorkspaceAllocator::new(&repo.0, &root).unwrap();
        let mut workspace = allocator.allocate("replace", &base).unwrap();
        let identity = workspace.identity().unwrap();
        workspace.verify_identity(identity).unwrap();

        let staging = root.join("stage-replace");
        fs::create_dir(&staging).unwrap();
        fs::write(staging.join("new.txt"), "sandbox content\n").unwrap();
        workspace.replace_contents(&staging).unwrap();
        assert!(!workspace.path().join("seed.txt").exists());
        assert_eq!(
            fs::read_to_string(workspace.path().join("new.txt")).unwrap(),
            "sandbox content\n"
        );
        let candidate = workspace.commit_all("fixture replace").unwrap();
        assert_eq!(
            git(
                &repo.0,
                ["rev-parse", &format!("{}^", candidate.commit_sha)]
            )
            .unwrap()
            .stdout,
            format!("{base}\n").as_bytes()
        );
        workspace.verify_identity(identity).unwrap();
        workspace.cleanup().unwrap();
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn discards_changes_outside_the_allowed_scope_before_candidate() {
        let repo = TempRepo::new();
        let base = repo.head();
        let root = std::env::temp_dir().join(format!("factory-scope-{}", Uuid::new_v4()));
        let allocator = WorkspaceAllocator::new(&repo.0, &root).unwrap();
        let mut workspace = allocator.allocate("scope", &base).unwrap();
        fs::create_dir_all(workspace.path().join("src")).unwrap();
        fs::write(
            workspace.path().join("src/allowed.txt"),
            "allowed
",
        )
        .unwrap();
        fs::write(workspace.path().join("seed.txt"), "lockfile churn\n").unwrap();
        fs::write(workspace.path().join("notes.txt"), "outside\n").unwrap();
        let discarded = workspace
            .discard_changes_outside(&["src".to_owned()])
            .unwrap();
        assert_eq!(discarded, 2);
        assert_eq!(
            fs::read_to_string(workspace.path().join("seed.txt")).unwrap(),
            "base\n"
        );
        assert!(workspace.path().join("src/allowed.txt").exists());
        assert!(!workspace.path().join("notes.txt").exists());
        let candidate = workspace.commit_all("scoped candidate").unwrap();
        let changed = git(
            &repo.0,
            ["diff", "--name-only", &base, &candidate.commit_sha],
        )
        .unwrap();
        assert_eq!(
            String::from_utf8_lossy(&changed.stdout).trim(),
            "src/allowed.txt"
        );
        workspace.cleanup().unwrap();
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn reset_restores_the_frozen_base_after_reuse() {
        let repo = TempRepo::new();
        let base = repo.head();
        let root = std::env::temp_dir().join(format!("factory-reset-{}", Uuid::new_v4()));
        let allocator = WorkspaceAllocator::new(&repo.0, &root).unwrap();
        let mut workspace = allocator.allocate("reset", &base).unwrap();
        fs::write(workspace.path().join("seed.txt"), "dirty\n").unwrap();
        fs::write(workspace.path().join("untracked.txt"), "dirty\n").unwrap();
        workspace.reset_to_base().unwrap();
        assert_eq!(
            fs::read_to_string(workspace.path().join("seed.txt")).unwrap(),
            "base\n"
        );
        assert!(!workspace.path().join("untracked.txt").exists());
        workspace.cleanup().unwrap();
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn rejects_annotated_tag_object_oid_as_frozen_commit() {
        let repo = TempRepo::new();
        git(&repo.0, ["tag", "-a", "release", "-m", "release"]).unwrap();
        let tag_oid = String::from_utf8(
            git(&repo.0, ["rev-parse", "refs/tags/release"])
                .unwrap()
                .stdout,
        )
        .unwrap()
        .trim()
        .to_owned();
        let root = std::env::temp_dir().join(format!("factory-tag-attempts-{}", repo.head()));
        let allocator = WorkspaceAllocator::new(&repo.0, &root).unwrap();
        assert!(allocator.allocate("tag_oid", &tag_oid).is_err());
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn candidate_rejects_no_change_unrelated_and_merge_commits() {
        let repo = TempRepo::new();
        let base = repo.head();
        let root = std::env::temp_dir().join(format!("factory-ancestry-attempts-{base}"));
        let _ = fs::remove_dir_all(&root);
        let allocator = WorkspaceAllocator::new(&repo.0, &root).unwrap();

        let mut unchanged = allocator.allocate("unchanged", &base).unwrap();
        assert!(unchanged.candidate_revision().is_err());
        unchanged.cleanup().unwrap();

        let tree = String::from_utf8(
            git(&repo.0, ["rev-parse", &format!("{base}^{{tree}}")])
                .unwrap()
                .stdout,
        )
        .unwrap()
        .trim()
        .to_owned();
        let unrelated = String::from_utf8(
            git(&repo.0, ["commit-tree", &tree, "-m", "unrelated"])
                .unwrap()
                .stdout,
        )
        .unwrap()
        .trim()
        .to_owned();
        let mut unrelated_attempt = allocator.allocate("unrelated", &base).unwrap();
        git(unrelated_attempt.path(), ["reset", "--hard", &unrelated]).unwrap();
        assert!(unrelated_attempt.candidate_revision().is_err());
        unrelated_attempt.cleanup().unwrap();

        fs::write(repo.0.join("side.txt"), "side\n").unwrap();
        git(&repo.0, ["add", "side.txt"]).unwrap();
        git(&repo.0, ["commit", "-qm", "side"]).unwrap();
        let side = repo.head();
        let merge = String::from_utf8(
            git(
                &repo.0,
                [
                    "commit-tree",
                    &tree,
                    "-p",
                    &base,
                    "-p",
                    &side,
                    "-m",
                    "merge",
                ],
            )
            .unwrap()
            .stdout,
        )
        .unwrap()
        .trim()
        .to_owned();
        let mut merge_attempt = allocator.allocate("merge", &base).unwrap();
        git(merge_attempt.path(), ["reset", "--hard", &merge]).unwrap();
        assert!(merge_attempt.candidate_revision().is_err());
        merge_attempt.cleanup().unwrap();
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn recovery_clears_stale_directory_before_allocation() {
        let repo = TempRepo::new();
        let base = repo.head();
        let root = std::env::temp_dir().join(format!("factory-recover-dir-{}", Uuid::new_v4()));
        let allocator = WorkspaceAllocator::new(&repo.0, &root).unwrap();
        let stale_path = root.join("verify-stale-dir");
        fs::create_dir_all(stale_path.join("nested")).unwrap();
        fs::write(stale_path.join("nested/stale.txt"), "stale\n").unwrap();
        assert!(
            allocator.allocate("verify-stale-dir", &base).is_err(),
            "strict allocation must still reject an existing stale directory"
        );
        let mut workspace = allocator
            .allocate_recovering("verify-stale-dir", &base)
            .unwrap();
        assert_eq!(workspace.path(), stale_path);
        assert_eq!(
            fs::read_to_string(workspace.path().join("seed.txt")).unwrap(),
            "base\n"
        );
        assert!(!workspace.path().join("nested/stale.txt").exists());
        assert!(worktree_registered(&repo.0, &stale_path).unwrap());
        workspace.cleanup().unwrap();
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn recovery_clears_git_registration_with_missing_directory() {
        let repo = TempRepo::new();
        let base = repo.head();
        let root = std::env::temp_dir().join(format!("factory-recover-reg-{}", Uuid::new_v4()));
        let allocator = WorkspaceAllocator::new(&repo.0, &root).unwrap();
        let stale = allocator.allocate("verify-missing-dir", &base).unwrap();
        let stale_path = stale.path().to_path_buf();
        fs::remove_dir_all(&stale_path).unwrap();
        assert!(worktree_registered(&repo.0, &stale_path).unwrap());
        assert!(!stale_path.exists());

        let mut workspace = allocator
            .allocate_recovering("verify-missing-dir", &base)
            .unwrap();
        assert_eq!(workspace.path(), stale_path.as_path());
        assert_eq!(
            fs::read_to_string(workspace.path().join("seed.txt")).unwrap(),
            "base\n"
        );
        assert!(worktree_registered(&repo.0, &stale_path).unwrap());
        workspace.cleanup().unwrap();
        let worktrees = git(&repo.0, ["worktree", "list", "--porcelain"]).unwrap();
        assert_eq!(
            String::from_utf8_lossy(&worktrees.stdout)
                .lines()
                .filter(|line| line.starts_with("worktree "))
                .count(),
            1
        );
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn recovery_clears_directory_and_registration_then_checks_out_base() {
        let repo = TempRepo::new();
        let base = repo.head();
        let root = std::env::temp_dir().join(format!("factory-recover-both-{}", Uuid::new_v4()));
        let allocator = WorkspaceAllocator::new(&repo.0, &root).unwrap();
        let stale = allocator.allocate("verify-both", &base).unwrap();
        let stale_path = stale.path().to_path_buf();
        fs::write(stale_path.join("dirty.txt"), "stale\n").unwrap();
        assert!(worktree_registered(&repo.0, &stale_path).unwrap());

        let mut workspace = allocator.allocate_recovering("verify-both", &base).unwrap();
        assert_eq!(workspace.path(), stale_path.as_path());
        assert!(!workspace.path().join("dirty.txt").exists());
        assert_eq!(
            fs::read_to_string(workspace.path().join("seed.txt")).unwrap(),
            "base\n"
        );
        fs::write(workspace.path().join("seed.txt"), "candidate\n").unwrap();
        git(workspace.path(), ["add", "seed.txt"]).unwrap();
        git(workspace.path(), ["commit", "-qm", "candidate"]).unwrap();
        let candidate = workspace.candidate_revision().unwrap();
        assert!(is_object_id(&candidate.commit_sha));
        workspace.cleanup().unwrap();
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn recovery_leaves_unrelated_registered_worktrees_untouched() {
        let repo = TempRepo::new();
        let base = repo.head();
        let root = std::env::temp_dir().join(format!("factory-recover-sibling-{}", Uuid::new_v4()));
        let allocator = WorkspaceAllocator::new(&repo.0, &root).unwrap();
        let mut sibling = allocator.allocate("attempt-sibling", &base).unwrap();
        let sibling_path = sibling.path().to_path_buf();
        fs::write(sibling_path.join("keep.txt"), "keep\n").unwrap();
        let mut missing_sibling = allocator
            .allocate("attempt-missing-sibling", &base)
            .unwrap();
        let missing_sibling_path = missing_sibling.path().to_path_buf();
        fs::remove_dir_all(&missing_sibling_path).unwrap();
        let stale = allocator.allocate("verify-target", &base).unwrap();
        let stale_path = stale.path().to_path_buf();
        fs::write(stale_path.join("stale.txt"), "stale\n").unwrap();

        let mut recovered = allocator
            .allocate_recovering("verify-target", &base)
            .unwrap();
        assert_eq!(recovered.path(), stale_path.as_path());
        assert!(!stale_path.join("stale.txt").exists());
        assert!(sibling_path.is_dir());
        assert_eq!(
            fs::read_to_string(sibling_path.join("keep.txt")).unwrap(),
            "keep\n"
        );
        assert!(worktree_registered(&repo.0, &sibling_path).unwrap());
        assert!(worktree_registered(&repo.0, &missing_sibling_path).unwrap());
        assert!(!missing_sibling_path.exists());

        recovered.cleanup().unwrap();
        sibling.cleanup().unwrap();
        missing_sibling.cleanup().unwrap();
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn recovery_fails_closed_when_stale_path_cannot_be_cleaned() {
        let repo = TempRepo::new();
        let base = repo.head();
        let root = std::env::temp_dir().join(format!("factory-recover-blocked-{}", Uuid::new_v4()));
        let allocator = WorkspaceAllocator::new(&repo.0, &root).unwrap();
        let blocked_path = root.join("verify-blocked");
        fs::write(&blocked_path, "not a directory\n").unwrap();
        let error = allocator
            .allocate_recovering("verify-blocked", &base)
            .unwrap_err();
        assert!(
            matches!(error, WorkspaceError::Cleanup(_)),
            "expected cleanup failure, got {error}"
        );
        assert_eq!(
            fs::read_to_string(&blocked_path).unwrap(),
            "not a directory\n"
        );
        assert!(!worktree_registered(&repo.0, &blocked_path).unwrap());

        let outside =
            std::env::temp_dir().join(format!("factory-recover-outside-{}", Uuid::new_v4()));
        fs::create_dir_all(&outside).unwrap();
        fs::write(outside.join("keep.txt"), "keep\n").unwrap();
        let link = root.join("verify-link");
        #[cfg(unix)]
        std::os::unix::fs::symlink(&outside, &link).unwrap();
        #[cfg(windows)]
        std::os::windows::fs::symlink_dir(&outside, &link).unwrap();
        assert!(allocator.allocate_recovering("verify-link", &base).is_err());
        assert_eq!(
            fs::read_to_string(outside.join("keep.txt")).unwrap(),
            "keep\n"
        );
        assert!(allocator.allocate_recovering("../escape", &base).is_err());
        let _ = fs::remove_dir_all(root);
        let _ = fs::remove_dir_all(outside);
    }
}
