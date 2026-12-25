//! Controlled Git import into Factory-managed project storage and
//! evidence-based toolchain discovery.
//!
//! Container deployments never accept an arbitrary host path. A Project is
//! imported from an HTTP(S) Git URL into the Factory-owned projects volume and
//! then registered by its managed path. Hooks, submodules, LFS smudging,
//! redirects, proxy environment and terminal prompts are disabled.
//!
//! GitHub imports never accept a user-supplied clone URL or token. The
//! credential is the existing encrypted Core connection, the URL is derived
//! from validated owner/repository coordinates, and the token reaches `git`
//! only through an ephemeral environment configuration, never argv or logs.
//!
//! Discovery reads bounded manifests from the exact recorded commit. It is
//! advisory evidence; it never grants a Capability or authorizes a check.

use std::{
    collections::{BTreeMap, BTreeSet},
    io::{Cursor, Read, Write},
    path::{Path, PathBuf},
    process::Stdio,
    time::Duration,
};

use chrono::Utc;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use tokio::{process::Command, time};

use crate::knowledge::RepositoryInventory;
use crate::lead::{QualityPolicy, SpecCheck, validate_mixed_checks};

const MAX_URL_BYTES: usize = 2048;
const CLONE_TIMEOUT: Duration = Duration::from_secs(300);
const SYNC_FETCH_TIMEOUT: Duration = Duration::from_secs(300);
const REV_PARSE_TIMEOUT: Duration = Duration::from_secs(30);
pub const MAX_PROJECT_NAME_CHARS: usize = 200;
const MAX_TREE_BYTES: usize = 8 * 1024 * 1024;
const MAX_MANIFEST_BYTES: usize = 256 * 1024;
const MAX_TREE_ENTRIES: usize = 100_000;
const MAX_DISCOVERY_CHECK_TIMEOUT_SECS: u32 = 300;
const PROVENANCE: &str = "git-tree-manifest-scan-v1";

#[derive(Debug, thiserror::Error)]
pub enum ImportError {
    #[error("project import input is invalid: {0}")]
    Invalid(String),
    #[error("repository import failed: {0}")]
    Git(String),
    #[error("repository import I/O failed: {0}")]
    Io(#[from] std::io::Error),
    #[error("repository discovery failed: {0}")]
    Discovery(String),
}

pub fn is_remote_repository(value: &str) -> bool {
    value.starts_with("https://") || value.starts_with("http://")
}

pub fn validate_url(value: &str, allow_insecure_http: bool) -> Result<(), ImportError> {
    if value.len() > MAX_URL_BYTES
        || value.trim() != value
        || value
            .chars()
            .any(|character| character.is_control() || character.is_whitespace())
        || value.contains('@')
        || value.starts_with('-')
    {
        return Err(ImportError::Invalid(
            "repository URL has an unsafe shape".into(),
        ));
    }
    let url = reqwest::Url::parse(value)
        .map_err(|_| ImportError::Invalid("repository URL is not absolute".into()))?;
    if url.scheme() != "https" && !(allow_insecure_http && url.scheme() == "http") {
        return Err(ImportError::Invalid("repository URL must use HTTPS".into()));
    }
    if url.username() != "" || url.password().is_some() {
        return Err(ImportError::Invalid(
            "repository URL must not contain credentials".into(),
        ));
    }
    if url.host_str().is_none() || url.query().is_some() || url.fragment().is_some() {
        return Err(ImportError::Invalid(
            "repository URL must be a clean HTTP(S) origin path".into(),
        ));
    }
    Ok(())
}

/// Resolve an explicit local import only inside the operator-approved root.
/// Canonicalization rejects `..`, symlink targets and any other path that
/// escapes the root. A missing root fails closed: no arbitrary host path.
pub fn approved_local_path(root: Option<&Path>, requested: &str) -> Result<PathBuf, ImportError> {
    let root = root.ok_or_else(|| {
        ImportError::Invalid(
            "local import requires an operator-approved FACTORY_PROJECTS_ROOT".into(),
        )
    })?;
    if requested.trim() != requested
        || requested.is_empty()
        || requested.len() > MAX_URL_BYTES
        || requested.chars().any(char::is_control)
    {
        return Err(ImportError::Invalid(
            "local repository path has an unsafe shape".into(),
        ));
    }
    let requested = PathBuf::from(requested);
    if !requested.is_absolute() {
        return Err(ImportError::Invalid(
            "local repository path must be absolute inside the managed root".into(),
        ));
    }
    let canonical_root = root.canonicalize().map_err(|error| {
        ImportError::Invalid(format!("managed projects root is unavailable: {error}"))
    })?;
    if !canonical_root.is_dir() {
        return Err(ImportError::Invalid(
            "managed projects root is not a directory".into(),
        ));
    }
    let canonical = requested.canonicalize().map_err(|error| {
        ImportError::Invalid(format!("local repository path is unavailable: {error}"))
    })?;
    if !canonical.starts_with(&canonical_root) {
        return Err(ImportError::Invalid(
            "local repository path is outside the managed projects root".into(),
        ));
    }
    Ok(canonical)
}

const MAX_ARCHIVE_BYTES: usize = 512 * 1024 * 1024;
const MAX_ARCHIVE_ENTRIES: usize = 20_000;
const MAX_ARCHIVE_FILE_BYTES: u64 = 64 * 1024 * 1024;

/// Import a folder uploaded by the browser as a ZIP archive. The archive is
/// extracted into a fresh directory inside the managed root; path traversal,
/// symlinks and oversized entries are rejected. A Git repository is initialized
/// when the uploaded folder does not already contain one.
pub fn import_archive(
    root: &Path,
    display_name: &str,
    idempotency_key: &str,
    bytes: &[u8],
) -> Result<PathBuf, ImportError> {
    if bytes.is_empty() || bytes.len() > MAX_ARCHIVE_BYTES {
        return Err(ImportError::Invalid("uploaded project archive size".into()));
    }
    if idempotency_key.trim().is_empty() {
        return Err(ImportError::Invalid(
            "project archive idempotency key".into(),
        ));
    }
    let canonical_root = root.canonicalize().map_err(|error| {
        ImportError::Invalid(format!("managed projects root is unavailable: {error}"))
    })?;
    if !canonical_root.is_dir() {
        return Err(ImportError::Invalid(
            "managed projects root is not a directory".into(),
        ));
    }
    let safe_name = display_name
        .chars()
        .map(|character| {
            if character.is_ascii_alphanumeric() || matches!(character, '-' | '_' | '.') {
                character
            } else {
                '-'
            }
        })
        .collect::<String>()
        .trim_matches('-')
        .chars()
        .take(80)
        .collect::<String>();
    let base = if safe_name.is_empty() {
        "imported-project".to_owned()
    } else {
        safe_name
    };
    // The target is deterministic for one idempotency key and archive digest so
    // a transport retry replays the same Project registration. Reusing the key
    // for different bytes is refused before extraction or registration.
    let key_hash = crate::hashing::sha256_hex(idempotency_key);
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    let content_hash = format!("{:x}", hasher.finalize());
    let target_name = format!("{base}-{}-{}", &key_hash[..12], content_hash);
    let target = canonical_root.join(&target_name);
    let key_marker = format!("-{}-", &key_hash[..12]);
    let mut existing = None;
    for entry in std::fs::read_dir(&canonical_root)? {
        let entry = entry?;
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if let Some((_, suffix)) = name.split_once(&key_marker)
            && suffix.len() == 64
            && suffix.bytes().all(|byte| byte.is_ascii_hexdigit())
        {
            if existing.is_some() {
                return Err(ImportError::Invalid(
                    "project archive idempotency key matches multiple targets".into(),
                ));
            }
            existing = Some(name.into_owned());
        }
    }
    if let Some(name) = existing {
        if name != target_name {
            return Err(ImportError::Invalid(
                "project archive idempotency key was reused with different content or name".into(),
            ));
        }
        return approved_local_repository(Some(&canonical_root), &target.to_string_lossy());
    }
    let target = canonical_root.join(&target_name);
    match std::fs::create_dir(&target) {
        Ok(()) => {}
        Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {
            return approved_local_repository(Some(&canonical_root), &target.to_string_lossy());
        }
        Err(error) => return Err(error.into()),
    }
    let extracted = (|| -> Result<(), ImportError> {
        let mut archive = zip::ZipArchive::new(Cursor::new(bytes))
            .map_err(|error| ImportError::Discovery(format!("ZIP archive is invalid: {error}")))?;
        if archive.len() > MAX_ARCHIVE_ENTRIES {
            return Err(ImportError::Invalid(
                "uploaded project archive contains too many entries".into(),
            ));
        }
        let mut total = 0u64;
        for index in 0..archive.len() {
            let mut entry = archive.by_index(index).map_err(|error| {
                ImportError::Discovery(format!("ZIP entry is invalid: {error}"))
            })?;
            let Some(relative) = entry.enclosed_name() else {
                return Err(ImportError::Invalid(
                    "uploaded project archive contains an unsafe path".into(),
                ));
            };
            let mode = entry.unix_mode().unwrap_or(0);
            if mode & 0o170000 == 0o120000 {
                return Err(ImportError::Invalid(
                    "uploaded project archive contains a symlink".into(),
                ));
            }
            let destination = target.join(&relative);
            if entry.is_dir() {
                std::fs::create_dir_all(&destination)?;
                continue;
            }
            if entry.size() > MAX_ARCHIVE_FILE_BYTES {
                return Err(ImportError::Invalid(
                    "uploaded project archive contains an oversized file".into(),
                ));
            }
            total = total.saturating_add(entry.size());
            if total > MAX_ARCHIVE_BYTES as u64 {
                return Err(ImportError::Invalid(
                    "uploaded project archive expands beyond the size limit".into(),
                ));
            }
            if let Some(parent) = destination.parent() {
                std::fs::create_dir_all(parent)?;
            }
            let mut file = std::fs::File::create(&destination)?;
            std::io::copy(&mut entry, &mut file)?;
            file.flush()?;
        }
        if !target.join(".git").is_dir() {
            initialize_git_repository(&target)?;
        }
        Ok(())
    })();
    if let Err(error) = extracted {
        let _ = std::fs::remove_dir_all(&target);
        return Err(error);
    }
    let approved = approved_local_repository(Some(&canonical_root), &target.to_string_lossy());
    if approved.is_err() {
        let _ = std::fs::remove_dir_all(&target);
    }
    approved
}

fn initialize_git_repository(path: &Path) -> Result<(), ImportError> {
    let run = |args: &[&str]| -> Result<(), ImportError> {
        let output = std::process::Command::new("git")
            .args(["-C", &path.to_string_lossy()])
            .args(args)
            .env_clear()
            .env("PATH", "/usr/bin:/bin")
            .env("GIT_AUTHOR_NAME", "Factory Import")
            .env("GIT_AUTHOR_EMAIL", "factory-import@localhost")
            .env("GIT_COMMITTER_NAME", "Factory Import")
            .env("GIT_COMMITTER_EMAIL", "factory-import@localhost")
            .output()
            .map_err(|error| ImportError::Git(format!("Git initialization failed: {error}")))?;
        if !output.status.success() {
            return Err(ImportError::Git(
                String::from_utf8_lossy(&output.stderr).trim().to_owned(),
            ));
        }
        Ok(())
    };
    run(&["init", "-q"])?;
    run(&["add", "-A"])?;
    run(&["commit", "-qm", "Import local project folder"])?;
    Ok(())
}

/// Validate a local repository path after Git resolves its actual top level.
/// `approved_local_path` checks the requested directory; Git can still resolve
/// a parent worktree outside the approved root if that directory is nested in
/// one. Registration must revalidate the resolved repository root.
pub fn approved_local_repository(
    root: Option<&Path>,
    requested: &str,
) -> Result<PathBuf, ImportError> {
    let canonical = approved_local_path(root, requested)?;
    let root = root.ok_or_else(|| {
        ImportError::Invalid(
            "local import requires an operator-approved FACTORY_PROJECTS_ROOT".into(),
        )
    })?;
    let canonical_root = root.canonicalize().map_err(|error| {
        ImportError::Invalid(format!("managed projects root is unavailable: {error}"))
    })?;
    let path = canonical
        .to_str()
        .ok_or_else(|| ImportError::Invalid("local repository path encoding".into()))?;
    let output = std::process::Command::new("git")
        .args(["-C", path, "rev-parse", "--show-toplevel"])
        .env_clear()
        .env("PATH", "/usr/bin:/bin")
        .output()
        .map_err(|error| {
            ImportError::Invalid(format!("Git top-level resolution failed: {error}"))
        })?;
    if !output.status.success() {
        return Err(ImportError::Invalid(
            "path is not inside a Git worktree".into(),
        ));
    }
    let top = String::from_utf8(output.stdout)
        .map_err(|_| ImportError::Invalid("Git top-level output encoding".into()))?;
    let top = top
        .strip_suffix('\n')
        .ok_or_else(|| ImportError::Invalid("Git top-level output terminator".into()))?;
    let top = PathBuf::from(top).canonicalize().map_err(|error| {
        ImportError::Invalid(format!("Git top-level path is unavailable: {error}"))
    })?;
    if !top.starts_with(&canonical_root) {
        return Err(ImportError::Invalid(
            "the Git worktree root is outside the managed projects root".into(),
        ));
    }
    Ok(canonical)
}

pub async fn import(
    url: &str,
    root: &Path,
    allow_insecure_http: bool,
) -> Result<PathBuf, ImportError> {
    validate_url(url, allow_insecure_http)?;
    import_url(url, root, allow_insecure_http, None).await
}

/// Import a GitHub repository through the existing encrypted connection. The
/// caller supplies the already-decrypted short-lived token; Core derives the
/// clone URL from coordinates and never accepts a URL from Office.
pub async fn import_github(
    owner: &str,
    repo: &str,
    token: &str,
    root: &Path,
) -> Result<PathBuf, ImportError> {
    let url = github_clone_url(owner, repo)?;
    if token.len() < 16 || token.len() > 512 || !token.bytes().all(|byte| byte.is_ascii_graphic()) {
        return Err(ImportError::Invalid(
            "GitHub credential has an unsafe shape".into(),
        ));
    }
    import_url(&url, root, false, Some(token)).await
}

pub fn github_clone_url(owner: &str, repo: &str) -> Result<String, ImportError> {
    crate::github::validate_repo_coordinates(owner, repo)
        .map_err(|_| ImportError::Invalid("GitHub owner or repository is invalid".into()))?;
    Ok(format!("https://github.com/{owner}/{repo}.git"))
}

async fn import_url(
    url: &str,
    root: &Path,
    allow_insecure_http: bool,
    token: Option<&str>,
) -> Result<PathBuf, ImportError> {
    if !root.is_absolute() {
        return Err(ImportError::Invalid(
            "managed project root must be absolute".into(),
        ));
    }
    std::fs::create_dir_all(root)?;
    let canonical_root = root.canonicalize()?;
    let digest = Sha256::digest(url.as_bytes());
    let slug: String = digest
        .iter()
        .take(12)
        .map(|byte| format!("{byte:02x}"))
        .collect();
    let destination = canonical_root.join(format!("project-{slug}"));
    match std::fs::symlink_metadata(&destination) {
        Ok(metadata) if metadata.file_type().is_symlink() => {
            return Err(ImportError::Invalid(
                "managed project destination is a symlink".into(),
            ));
        }
        Ok(metadata) if metadata.is_dir() => {
            if destination.join(".git").is_dir() {
                return Ok(destination);
            }
            return Err(ImportError::Invalid(
                "managed project destination is not a Git repository".into(),
            ));
        }
        Ok(_) => {
            return Err(ImportError::Invalid(
                "managed project destination is not a directory".into(),
            ));
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(error) => return Err(ImportError::Io(error)),
    }
    let temporary = canonical_root.join(format!(".import-{}", uuid::Uuid::new_v4()));
    let result = clone(url, &temporary, allow_insecure_http, token).await;
    match result {
        Ok(()) => {
            if let Err(error) = std::fs::rename(&temporary, &destination) {
                let _ = std::fs::remove_dir_all(&temporary);
                return Err(ImportError::Io(error));
            }
            Ok(destination)
        }
        Err(error) => {
            let _ = std::fs::remove_dir_all(&temporary);
            Err(error)
        }
    }
}

fn git_hardening_env(
    allow_insecure_http: bool,
    token: Option<&str>,
    allow_local_protocol: bool,
) -> Vec<(String, String)> {
    let mut config = vec![
        ("http.followRedirects".to_owned(), "false".to_owned()),
        ("credential.helper".to_owned(), String::new()),
        ("http.proxy".to_owned(), String::new()),
    ];
    if let Some(token) = token {
        config.push((
            "http.extraHeader".to_owned(),
            format!(
                "Authorization: Basic {}",
                base64_standard(format!("x-access-token:{token}").as_bytes())
            ),
        ));
    }
    let protocol = if allow_local_protocol {
        "file"
    } else if allow_insecure_http {
        "https:http"
    } else {
        "https"
    };
    let mut env = vec![
        ("GIT_TERMINAL_PROMPT".into(), "0".into()),
        ("GIT_CONFIG_NOSYSTEM".into(), "1".into()),
        ("GIT_CONFIG_GLOBAL".into(), "/dev/null".into()),
        ("GIT_LFS_SKIP_SMUDGE".into(), "1".into()),
        ("GIT_ALLOW_PROTOCOL".into(), protocol.into()),
        ("NO_PROXY".into(), "*".into()),
        ("no_proxy".into(), "*".into()),
        ("HTTP_PROXY".into(), String::new()),
        ("HTTPS_PROXY".into(), String::new()),
        ("ALL_PROXY".into(), String::new()),
        ("http_proxy".into(), String::new()),
        ("https_proxy".into(), String::new()),
        ("all_proxy".into(), String::new()),
        ("GIT_CONFIG_COUNT".into(), config.len().to_string()),
    ];
    for (index, (key, value)) in config.iter().enumerate() {
        env.push((format!("GIT_CONFIG_KEY_{index}"), key.clone()));
        env.push((format!("GIT_CONFIG_VALUE_{index}"), value.clone()));
    }
    env
}

fn redact_git_error(stderr: &[u8], token: Option<&str>) -> String {
    let mut detail: String = String::from_utf8_lossy(stderr).chars().take(512).collect();
    if let Some(token) = token {
        let encoded = base64_standard(format!("x-access-token:{token}").as_bytes());
        detail = detail.replace(&format!("Authorization: Basic {encoded}"), "<redacted>");
        detail = detail.replace(&encoded, "<redacted>");
        detail = detail.replace(token, "<redacted>");
    }
    detail
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .trim()
        .to_owned()
}

struct GitCommandSpec {
    args: Vec<String>,
    env: Vec<(String, String)>,
}

impl GitCommandSpec {
    fn build(
        url: &str,
        destination: &Path,
        allow_insecure_http: bool,
        token: Option<&str>,
    ) -> Self {
        let mut args = vec![
            "-c".into(),
            "core.hooksPath=/dev/null".into(),
            "-c".into(),
            "protocol.file.allow=never".into(),
            "-c".into(),
            "protocol.ext.allow=never".into(),
            "clone".into(),
            "--quiet".into(),
            "--no-hardlinks".into(),
            "--no-recurse-submodules".into(),
            "--".into(),
            url.into(),
            destination.to_string_lossy().into_owned(),
        ];
        let env = git_hardening_env(allow_insecure_http, token, false);
        args.shrink_to_fit();
        Self { args, env }
    }
}

struct GitFetchSpec {
    args: Vec<String>,
    env: Vec<(String, String)>,
}

impl GitFetchSpec {
    fn build(
        url: &str,
        branch: &str,
        allow_insecure_http: bool,
        token: Option<&str>,
        allow_local_protocol: bool,
    ) -> Self {
        let mut args = vec![
            "-c".into(),
            "core.hooksPath=/dev/null".into(),
            "-c".into(),
            if allow_local_protocol {
                "protocol.file.allow=always".into()
            } else {
                "protocol.file.allow=never".into()
            },
            "-c".into(),
            "protocol.ext.allow=never".into(),
            "fetch".into(),
            "--quiet".into(),
            "--no-tags".into(),
            "--no-recurse-submodules".into(),
            "--".into(),
            url.into(),
            format!("refs/heads/{branch}:refs/factory/sync/{branch}"),
        ];
        args.shrink_to_fit();
        Self {
            args,
            env: git_hardening_env(allow_insecure_http, token, allow_local_protocol),
        }
    }
}

/// Fetch one branch from the configured remote into a private sync ref without
/// touching the working tree, branches or Project base commit. Returns the
/// exact fetched commit id; the token reaches `git` only through ephemeral
/// process configuration and is redacted from any error detail.
pub async fn refresh_remote_reference(
    repository: &Path,
    url: &str,
    branch: &str,
    allow_insecure_http: bool,
    token: Option<&str>,
) -> Result<String, ImportError> {
    validate_url(url, allow_insecure_http)?;
    crate::github::validate_default_branch(branch)
        .map_err(|_| ImportError::Invalid("remote sync branch has an unsafe shape".into()))?;
    if branch.contains("@{") {
        return Err(ImportError::Invalid(
            "remote sync branch has an unsafe shape".into(),
        ));
    }
    if let Some(token) = token
        && (token.is_empty()
            || token.len() > 512
            || !token.bytes().all(|byte| byte.is_ascii_graphic()))
    {
        return Err(ImportError::Invalid(
            "GitHub credential has an unsafe shape".into(),
        ));
    }
    fetch_remote_ref_impl(repository, url, branch, allow_insecure_http, token, false).await
}

/// Advance the managed checkout to an exact fetched commit after Core has
/// accepted a base-commit transition. The managed repository is Factory-owned
/// storage; its working tree must match the recorded base commit so environment
/// builds and project file projections never read a stale tree. Hooks, local
/// protocols and user configuration are disabled.
pub async fn sync_managed_working_tree(repository: &Path, commit: &str) -> Result<(), ImportError> {
    if !is_commit_id(commit) {
        return Err(ImportError::Invalid(
            "working tree commit is not an exact commit id".into(),
        ));
    }
    let mut command = Command::new("git");
    command
        .arg("-C")
        .arg(repository)
        .args([
            "-c",
            "core.hooksPath=/dev/null",
            "-c",
            "protocol.file.allow=never",
            "-c",
            "protocol.ext.allow=never",
            "reset",
            "--quiet",
            "--hard",
        ])
        .arg(commit)
        .env_clear()
        .env("PATH", "/usr/bin:/bin")
        .env("HOME", "/tmp")
        .env("TERM", "dumb")
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    let output = time::timeout(SYNC_FETCH_TIMEOUT, command.output())
        .await
        .map_err(|_| ImportError::Git("working tree sync timed out".into()))?
        .map_err(ImportError::Io)?;
    if !output.status.success() {
        return Err(ImportError::Git(redact_git_error(&output.stderr, None)));
    }
    Ok(())
}

async fn fetch_remote_ref_impl(
    repository: &Path,
    url: &str,
    branch: &str,
    allow_insecure_http: bool,
    token: Option<&str>,
    allow_local_protocol: bool,
) -> Result<String, ImportError> {
    let spec = GitFetchSpec::build(
        url,
        branch,
        allow_insecure_http,
        token,
        allow_local_protocol,
    );
    let mut command = Command::new("git");
    command
        .arg("-C")
        .arg(repository)
        .args(&spec.args)
        .env_clear()
        .env("PATH", "/usr/bin:/bin")
        .env("HOME", "/tmp")
        .env("TERM", "dumb")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    for (key, value) in spec.env {
        command.env(key, value);
    }
    let output = time::timeout(SYNC_FETCH_TIMEOUT, command.output())
        .await
        .map_err(|_| ImportError::Git("remote fetch timed out".into()))?
        .map_err(ImportError::Io)?;
    if !output.status.success() {
        return Err(ImportError::Git(redact_git_error(&output.stderr, token)));
    }
    let reference = format!("refs/factory/sync/{branch}");
    let mut command = Command::new("git");
    command
        .arg("-C")
        .arg(repository)
        .args([
            "-c",
            "core.hooksPath=/dev/null",
            "-c",
            "protocol.file.allow=never",
            "-c",
            "protocol.ext.allow=never",
            "rev-parse",
            "--verify",
            "--quiet",
        ])
        .arg(&reference)
        .env_clear()
        .env("PATH", "/usr/bin:/bin")
        .env("HOME", "/tmp")
        .env("TERM", "dumb")
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    let output = time::timeout(REV_PARSE_TIMEOUT, command.output())
        .await
        .map_err(|_| ImportError::Git("remote ref resolution timed out".into()))?
        .map_err(ImportError::Io)?;
    if !output.status.success() {
        return Err(ImportError::Git(redact_git_error(&output.stderr, token)));
    }
    let commit = String::from_utf8_lossy(&output.stdout).trim().to_owned();
    if !is_commit_id(&commit) {
        return Err(ImportError::Git(
            "remote ref did not resolve to an exact commit".into(),
        ));
    }
    Ok(commit.to_ascii_lowercase())
}

async fn clone(
    url: &str,
    destination: &Path,
    allow_insecure_http: bool,
    token: Option<&str>,
) -> Result<(), ImportError> {
    let spec = GitCommandSpec::build(url, destination, allow_insecure_http, token);
    let mut command = Command::new("git");
    command
        .args(&spec.args)
        .env_clear()
        .env("PATH", "/usr/bin:/bin")
        .env("HOME", "/tmp")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    for (key, value) in spec.env {
        command.env(key, value);
    }
    let output = time::timeout(CLONE_TIMEOUT, command.output())
        .await
        .map_err(|_| ImportError::Git("clone timed out".into()))?
        .map_err(ImportError::Io)?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        let mut detail: String = stderr.chars().take(512).collect();
        if let Some(token) = token {
            detail = detail.replace(token, "<redacted>");
        }
        return Err(ImportError::Git(
            detail
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" ")
                .trim()
                .to_owned(),
        ));
    }
    Ok(())
}

fn base64_standard(input: &[u8]) -> String {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut encoded = String::with_capacity(input.len().div_ceil(3) * 4);
    for chunk in input.chunks(3) {
        let first = chunk[0];
        let second = chunk.get(1).copied().unwrap_or(0);
        let third = chunk.get(2).copied().unwrap_or(0);
        encoded.push(ALPHABET[(first >> 2) as usize] as char);
        encoded.push(ALPHABET[(((first & 0b0000_0011) << 4) | (second >> 4)) as usize] as char);
        if chunk.len() > 1 {
            encoded.push(ALPHABET[(((second & 0b0000_1111) << 2) | (third >> 6)) as usize] as char);
        } else {
            encoded.push('=');
        }
        if chunk.len() > 2 {
            encoded.push(ALPHABET[(third & 0b0011_1111) as usize] as char);
        } else {
            encoded.push('=');
        }
    }
    encoded
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DiscoveredToolchain {
    pub id: String,
    pub label: String,
    pub manifests: Vec<String>,
    pub evidence: Vec<String>,
    pub suggested_capability: Option<String>,
    pub suggested_checks: Vec<SpecCheck>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectDiscovery {
    pub base_commit: String,
    pub toolchains: Vec<DiscoveredToolchain>,
    pub suggested_capabilities: Vec<String>,
    pub suggested_checks: Vec<SpecCheck>,
    pub scanned_manifests: Vec<String>,
    pub inventory: RepositoryInventory,
    pub truncated: bool,
    pub skipped_entries: usize,
    pub provenance: String,
    pub scanned_at: String,
}

/// Discovery-owned quality preset data. Core never validates against these
/// names or presets; the returned object is ordinary configurable policy.
pub fn suggested_quality_policy(capabilities: &[String]) -> QualityPolicy {
    let has = |token: &str| capabilities.iter().any(|capability| capability == token);
    let required_kinds = if has("browser") {
        vec!["format", "test", "functional", "negative", "browser"]
    } else if has("node-toolchain") {
        vec!["format", "test", "functional", "negative"]
    } else {
        vec!["build", "test", "functional", "negative"]
    };
    QualityPolicy {
        required_kinds: required_kinds.into_iter().map(str::to_owned).collect(),
        required_tags: Vec::new(),
    }
}

/// Scan bounded known manifests at `base_commit` from the Git object store.
/// Working-tree changes, host paths and symlink targets never contribute.
pub fn discover(repository: &Path, base_commit: &str) -> Result<ProjectDiscovery, ImportError> {
    if !is_commit_id(base_commit) {
        return Err(ImportError::Discovery(
            "discovery base must be an exact commit id".into(),
        ));
    }
    // One shared committed-tree scan through the adapter registry powers both
    // dependency/knowledge inventory and project discovery. Working-tree
    // changes, host paths and symlink targets never contribute.
    let scanned = crate::manifest_adapters::scan_committed_tree(repository, base_commit)
        .map_err(ImportError::Discovery)?;
    let contents = scanned.contents;
    let inventory = scanned.inventory;
    let skipped_entries = scanned.skipped_entries;
    let truncated = scanned.truncated || inventory.truncated;
    let has = |name: &str| first_manifest(&contents, name).is_some();
    let has_suffix = |suffix: &str| {
        contents
            .keys()
            .any(|path| path.to_lowercase().ends_with(&suffix.to_lowercase()))
    };
    let path_names = scanned
        .all_paths
        .iter()
        .map(|path| path.to_lowercase())
        .collect::<Vec<_>>();

    let mut toolchains = Vec::new();
    if has("Cargo.toml") || has_suffix("rust-toolchain.toml") || has_suffix("rust-toolchain") {
        toolchains.push(rust_toolchain(&contents));
    }
    if has("package.json") {
        toolchains.push(node_toolchain(
            &contents,
            has("pnpm-lock.yaml"),
            has("yarn.lock"),
            has("bun.lockb") || has("bun.lock"),
            path_names
                .iter()
                .any(|path| path.contains("playwright.config")),
            path_names
                .iter()
                .any(|path| path.contains("cypress.config")),
        ));
    }
    if has("go.mod") {
        toolchains.push(go_toolchain(&contents));
    }
    if has("pyproject.toml")
        || has("setup.py")
        || has("setup.cfg")
        || has("requirements.txt")
        || has("Pipfile")
    {
        toolchains.push(python_toolchain(&contents));
    }
    if has_suffix(".csproj") || has_suffix(".fsproj") || has_suffix(".vbproj") || has_suffix(".sln")
    {
        toolchains.push(dotnet_toolchain(&contents));
    }
    if has("pom.xml") {
        toolchains.push(java_toolchain("maven", &contents));
    }
    if has("build.gradle") || has("build.gradle.kts") {
        toolchains.push(java_toolchain("gradle", &contents));
    }
    if has("composer.json") {
        toolchains.push(manifest_toolchain(
            "php",
            "PHP (Composer)",
            &contents,
            &["composer.json"],
            Some("generic-toolchain".into()),
            vec![check(
                "php-composer-validate",
                "build",
                "Validate composer.json without publishing metadata",
                &["composer", "validate", "--no-check-publish"],
            )],
        ));
    }
    if has("Gemfile") {
        toolchains.push(ruby_toolchain(&contents));
    }
    if has("mix.exs") {
        toolchains.push(manifest_toolchain(
            "elixir",
            "Elixir (Mix)",
            &contents,
            &["mix.exs"],
            Some("generic-toolchain".into()),
            vec![check(
                "elixir-mix-test",
                "test",
                "Run the Mix test suite",
                &["mix", "test"],
            )],
        ));
    }
    if has("pubspec.yaml") {
        let flutter = first_manifest(&contents, "pubspec.yaml")
            .is_some_and(|value| value.to_lowercase().contains("flutter"));
        toolchains.push(manifest_toolchain(
            if flutter { "flutter" } else { "dart" },
            if flutter {
                "Dart (Flutter)"
            } else {
                "Dart (pub)"
            },
            &contents,
            &["pubspec.yaml"],
            Some("generic-toolchain".into()),
            vec![check(
                if flutter { "flutter-test" } else { "dart-test" },
                "test",
                "Run the Dart test suite",
                if flutter {
                    &["flutter", "test"]
                } else {
                    &["dart", "test"]
                },
            )],
        ));
    }
    if has("Package.swift") {
        toolchains.push(manifest_toolchain(
            "swift",
            "Swift Package Manager",
            &contents,
            &["Package.swift"],
            Some("generic-toolchain".into()),
            vec![check(
                "swift-test",
                "test",
                "Run the Swift package tests",
                &["swift", "test"],
            )],
        ));
    }
    if has("CMakeLists.txt") {
        toolchains.push(manifest_toolchain(
            "cmake",
            "CMake",
            &contents,
            &["CMakeLists.txt"],
            Some("generic-toolchain".into()),
            Vec::new(),
        ));
    }
    if has("Dockerfile") || has("compose.yaml") || has("compose.yml") || has("docker-compose.yml") {
        toolchains.push(container_toolchain(&contents));
    }
    let browser_evidence = first_manifest(&contents, "package.json")
        .and_then(|value| serde_json::from_str::<serde_json::Value>(value).ok())
        .map(package_browser_dependency)
        .unwrap_or(false)
        || path_names
            .iter()
            .any(|path| path.contains("playwright.config") || path.contains("cypress.config"));
    if browser_evidence && !toolchains.iter().any(|toolchain| toolchain.id == "browser") {
        toolchains.push(DiscoveredToolchain {
            id: "browser".into(),
            label: "Browser automation".into(),
            manifests: browser_manifest_paths(&contents),
            evidence: vec!["browser test configuration or dependency detected".into()],
            suggested_capability: Some("browser".into()),
            suggested_checks: browser_checks(&contents),
        });
    }

    let mut capabilities = BTreeSet::new();
    capabilities.insert("repository-edit".to_owned());
    for toolchain in &toolchains {
        if let Some(capability) = &toolchain.suggested_capability {
            capabilities.insert(capability.clone());
        }
    }
    const SUGGESTED_CAPABILITY_ORDER: &[&str] = &[
        "repository-edit",
        "node-toolchain",
        "generic-toolchain",
        "browser",
    ];
    let mut suggested_capabilities = capabilities.into_iter().collect::<Vec<_>>();
    suggested_capabilities.sort_by_key(|capability| {
        SUGGESTED_CAPABILITY_ORDER
            .iter()
            .position(|known| known == capability)
            .unwrap_or(SUGGESTED_CAPABILITY_ORDER.len())
    });
    let mut suggested_checks = Vec::new();
    for toolchain in &toolchains {
        for check in &toolchain.suggested_checks {
            if suggested_checks.len() >= 32 {
                break;
            }
            if suggested_checks
                .iter()
                .any(|existing: &SpecCheck| existing.id == check.id)
            {
                continue;
            }
            suggested_checks.push(check.clone());
        }
    }
    validate_mixed_checks(&suggested_checks)
        .map_err(|error| ImportError::Discovery(error.to_string()))?;

    Ok(ProjectDiscovery {
        base_commit: base_commit.to_owned(),
        toolchains,
        suggested_capabilities,
        suggested_checks,
        scanned_manifests: inventory.manifests.clone(),
        inventory,
        truncated,
        skipped_entries,
        provenance: PROVENANCE.into(),
        scanned_at: Utc::now().to_rfc3339(),
    })
}

pub(crate) struct TreeScan {
    pub(crate) paths: Vec<String>,
    pub(crate) truncated: bool,
    pub(crate) skipped_entries: usize,
}

/// Return the shared committed-tree knowledge inventory for a repository
/// commit. Used by Core's explorer/knowledge endpoints.
pub fn inventory_for_commit(
    repository: &Path,
    base_commit: &str,
) -> Result<RepositoryInventory, ImportError> {
    if !is_commit_id(base_commit) {
        return Err(ImportError::Discovery(
            "inventory base must be an exact commit id".into(),
        ));
    }
    crate::manifest_adapters::scan_committed_tree(repository, base_commit)
        .map(|scanned| scanned.inventory)
        .map_err(ImportError::Discovery)
}

pub(crate) fn git_tree(repository: &Path, base_commit: &str) -> Result<TreeScan, ImportError> {
    let mut command = std::process::Command::new("git");
    command
        .arg("-C")
        .arg(repository)
        .args([
            "ls-tree",
            "-r",
            "-z",
            "--name-only",
            "--full-tree",
            base_commit,
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .env_clear()
        .env("PATH", "/usr/bin:/bin")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", "/dev/null");
    let mut child = command
        .spawn()
        .map_err(|error| ImportError::Discovery(format!("git ls-tree could not start: {error}")))?;
    let mut stdout = child
        .stdout
        .take()
        .ok_or_else(|| ImportError::Discovery("git ls-tree stdout was unavailable".into()))?;
    let mut buffer = Vec::new();
    stdout
        .by_ref()
        .take((MAX_TREE_BYTES + 1) as u64)
        .read_to_end(&mut buffer)
        .map_err(|error| {
            ImportError::Discovery(format!("git ls-tree could not be read: {error}"))
        })?;
    drop(stdout);
    let mut truncated = buffer.len() > MAX_TREE_BYTES;
    if truncated {
        let _ = child.kill();
        let _ = child.wait();
        buffer.truncate(MAX_TREE_BYTES);
    } else {
        let status = child.wait().map_err(|error| {
            ImportError::Discovery(format!("git ls-tree could not finish: {error}"))
        })?;
        if !status.success() {
            return Err(ImportError::Discovery(
                "git ls-tree could not read the recorded commit".into(),
            ));
        }
    }
    if let Some(last) = buffer.iter().rposition(|byte| *byte == 0) {
        buffer.truncate(last + 1);
    } else {
        buffer.clear();
    }
    let mut paths = Vec::new();
    let mut skipped_entries = 0usize;
    for raw in buffer.split(|byte| *byte == 0) {
        if raw.is_empty() {
            continue;
        }
        if paths.len() >= MAX_TREE_ENTRIES {
            truncated = true;
            skipped_entries += 1;
            continue;
        }
        let Ok(path) = std::str::from_utf8(raw) else {
            skipped_entries += 1;
            continue;
        };
        if path.is_empty() || path.len() > 4_096 || path.chars().any(char::is_control) {
            skipped_entries += 1;
            continue;
        }
        paths.push(path.to_owned());
    }
    Ok(TreeScan {
        paths,
        truncated,
        skipped_entries,
    })
}

pub(crate) fn git_blob(
    repository: &Path,
    base_commit: &str,
    path: &str,
) -> Result<String, ImportError> {
    if path.contains('\0') || path.contains('\n') || path.starts_with('-') {
        return Err(ImportError::Discovery(
            "manifest path has an unsafe shape".into(),
        ));
    }
    let mut command = std::process::Command::new("git");
    command
        .arg("-C")
        .arg(repository)
        .arg("show")
        .arg(format!("{base_commit}:{path}"))
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .env_clear()
        .env("PATH", "/usr/bin:/bin")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", "/dev/null");
    let mut child = command
        .spawn()
        .map_err(|error| ImportError::Discovery(format!("git show could not start: {error}")))?;
    let mut stdout = child
        .stdout
        .take()
        .ok_or_else(|| ImportError::Discovery("git show stdout was unavailable".into()))?;
    let mut buffer = Vec::new();
    stdout
        .by_ref()
        .take((MAX_MANIFEST_BYTES + 1) as u64)
        .read_to_end(&mut buffer)
        .map_err(|error| ImportError::Discovery(format!("git show could not be read: {error}")))?;
    drop(stdout);
    let oversized = buffer.len() > MAX_MANIFEST_BYTES;
    if oversized {
        let _ = child.kill();
        let _ = child.wait();
        return Err(ImportError::Discovery(
            "manifest exceeds the bounded discovery size".into(),
        ));
    }
    let status = child
        .wait()
        .map_err(|error| ImportError::Discovery(format!("git show could not finish: {error}")))?;
    if !status.success() {
        return Err(ImportError::Discovery(
            "manifest could not be read from the recorded commit".into(),
        ));
    }
    String::from_utf8(buffer)
        .map_err(|_| ImportError::Discovery("manifest is not valid UTF-8 text".into()))
}

fn check(id: &str, kind: &str, description: &str, command: &[&str]) -> SpecCheck {
    SpecCheck {
        id: id.into(),
        kind: kind.into(),
        tags: Vec::new(),
        description: description.into(),
        command: command.iter().map(|value| (*value).to_owned()).collect(),
        expect_exit: 0,
        timeout_secs: MAX_DISCOVERY_CHECK_TIMEOUT_SECS,
        environment_plan_id: None,
        environment_spec_sha256: None,
    }
}

fn first_manifest<'a>(contents: &'a BTreeMap<String, String>, name: &str) -> Option<&'a String> {
    contents
        .iter()
        .find(|(path, _)| {
            path.rsplit('/')
                .next()
                .is_some_and(|candidate| candidate.eq_ignore_ascii_case(name))
        })
        .map(|(_, value)| value)
}

fn manifest_paths(contents: &BTreeMap<String, String>, names: &[&str]) -> Vec<String> {
    contents
        .keys()
        .filter(|path| {
            let name = path.rsplit('/').next().unwrap_or(path);
            names
                .iter()
                .any(|candidate| name.eq_ignore_ascii_case(candidate))
                || names.iter().any(|candidate| {
                    candidate.starts_with('.') && name.to_lowercase().ends_with(candidate)
                })
        })
        .cloned()
        .collect()
}

fn manifest_toolchain(
    id: &str,
    label: &str,
    contents: &BTreeMap<String, String>,
    manifest_names: &[&str],
    capability: Option<String>,
    checks: Vec<SpecCheck>,
) -> DiscoveredToolchain {
    DiscoveredToolchain {
        id: id.into(),
        label: label.into(),
        manifests: manifest_paths(contents, manifest_names),
        evidence: vec![format!("known {label} manifest detected")],
        suggested_capability: capability,
        suggested_checks: checks,
    }
}

fn rust_toolchain(contents: &BTreeMap<String, String>) -> DiscoveredToolchain {
    let manifests = manifest_paths(
        contents,
        &["Cargo.toml", "Cargo.lock", "rust-toolchain.toml"],
    );
    let mut evidence = vec!["Cargo manifest detected".into()];
    if first_manifest(contents, "Cargo.toml").is_some_and(|value| value.contains("[workspace]")) {
        evidence.push("Cargo workspace declared".into());
    }
    DiscoveredToolchain {
        id: "rust".into(),
        label: "Rust (Cargo)".into(),
        manifests,
        evidence,
        suggested_capability: Some("generic-toolchain".into()),
        suggested_checks: vec![
            check(
                "rust-format",
                "format",
                "Check Rust formatting without rewriting files",
                &["cargo", "fmt", "--all", "--", "--check"],
            ),
            check(
                "rust-clippy",
                "lint",
                "Run Clippy with warnings denied",
                &["cargo", "clippy", "--all-targets", "--", "-D", "warnings"],
            ),
            check(
                "rust-test",
                "test",
                "Run the Cargo test suite",
                &["cargo", "test", "--all-targets"],
            ),
        ],
    }
}

fn node_toolchain(
    contents: &BTreeMap<String, String>,
    pnpm: bool,
    yarn: bool,
    bun: bool,
    playwright_config: bool,
    cypress_config: bool,
) -> DiscoveredToolchain {
    let package = first_manifest(contents, "package.json")
        .and_then(|value| serde_json::from_str::<serde_json::Value>(value).ok());
    let (manager, run) = if pnpm {
        ("pnpm", vec!["pnpm", "run"])
    } else if yarn {
        ("yarn", vec!["yarn", "run"])
    } else if bun {
        ("bun", vec!["bun", "run"])
    } else {
        ("npm", vec!["npm", "run"])
    };
    let scripts = package
        .as_ref()
        .and_then(|value| value.get("scripts"))
        .and_then(serde_json::Value::as_object);
    let mut checks = Vec::new();
    if scripts.is_some_and(|value| value.contains_key("format:check")) {
        checks.push(check(
            "node-format",
            "format",
            "Run the repository's non-mutating format check script",
            &[run[0], run[1], "format:check"],
        ));
    }
    if scripts.is_some_and(|value| value.contains_key("lint")) {
        checks.push(check(
            "node-lint",
            "lint",
            "Run the repository's lint script",
            &[run[0], run[1], "lint"],
        ));
    }
    if scripts.is_some_and(|value| value.contains_key("test")) {
        checks.push(check(
            "node-test",
            "test",
            "Run the repository's test script",
            &[run[0], run[1], "test"],
        ));
    }
    if scripts.is_some_and(|value| value.contains_key("build")) {
        checks.push(check(
            "node-build",
            "build",
            "Run the repository's build script",
            &[run[0], run[1], "build"],
        ));
    }
    let manifests = manifest_paths(
        contents,
        &[
            "package.json",
            "package-lock.json",
            "pnpm-lock.yaml",
            "yarn.lock",
            "bun.lockb",
            "bun.lock",
        ],
    );
    let mut evidence = vec![format!("package.json detected; package manager {manager}")];
    if playwright_config {
        evidence.push("Playwright configuration detected".into());
    }
    if cypress_config {
        evidence.push("Cypress configuration detected".into());
    }
    DiscoveredToolchain {
        id: "node".into(),
        label: "Node.js".into(),
        manifests,
        evidence,
        suggested_capability: Some("node-toolchain".into()),
        suggested_checks: checks,
    }
}

fn go_toolchain(contents: &BTreeMap<String, String>) -> DiscoveredToolchain {
    DiscoveredToolchain {
        id: "go".into(),
        label: "Go modules".into(),
        manifests: manifest_paths(contents, &["go.mod", "go.sum"]),
        evidence: vec!["go.mod detected".into()],
        suggested_capability: Some("generic-toolchain".into()),
        suggested_checks: vec![
            check(
                "go-vet",
                "lint",
                "Run Go static analysis on all packages",
                &["go", "vet", "./..."],
            ),
            check(
                "go-test",
                "test",
                "Run the project's Go unit tests",
                &["go", "test", "./..."],
            ),
            check(
                "go-build",
                "build",
                "Build the discovered Go packages",
                &["go", "build", "./..."],
            ),
        ],
    }
}

fn python_toolchain(contents: &BTreeMap<String, String>) -> DiscoveredToolchain {
    let mut evidence = Vec::new();
    let mut checks = Vec::new();
    let manifests = manifest_paths(
        contents,
        &[
            "pyproject.toml",
            "setup.py",
            "setup.cfg",
            "requirements.txt",
            "Pipfile",
        ],
    );
    let lower = contents
        .values()
        .map(|value| value.to_lowercase())
        .collect::<Vec<_>>()
        .join("\n");
    if lower.contains("pytest") {
        evidence.push("pytest configuration or dependency detected".into());
        checks.push(check(
            "python-pytest",
            "test",
            "Run the pytest suite quietly",
            &["python", "-m", "pytest", "-q"],
        ));
    }
    if lower.contains("ruff") {
        evidence.push("Ruff configuration or dependency detected".into());
        checks.push(check(
            "python-ruff",
            "lint",
            "Run Ruff checks",
            &["ruff", "check", "."],
        ));
    }
    if lower.contains("black") {
        evidence.push("Black configuration or dependency detected".into());
        checks.push(check(
            "python-black",
            "format",
            "Check Black formatting without rewriting files",
            &["black", "--check", "."],
        ));
    }
    if lower.contains("mypy") {
        evidence.push("mypy configuration or dependency detected".into());
        checks.push(check(
            "python-mypy",
            "lint",
            "Run the mypy type checks",
            &["mypy", "."],
        ));
    }
    if evidence.is_empty() {
        evidence.push("Python manifest detected; no single safe test command inferred".into());
    }
    DiscoveredToolchain {
        id: "python".into(),
        label: "Python".into(),
        manifests,
        evidence,
        suggested_capability: Some("generic-toolchain".into()),
        suggested_checks: checks,
    }
}

fn dotnet_toolchain(contents: &BTreeMap<String, String>) -> DiscoveredToolchain {
    DiscoveredToolchain {
        id: "dotnet".into(),
        label: ".NET".into(),
        manifests: contents
            .keys()
            .filter(|path| {
                let lower = path.to_lowercase();
                lower.ends_with(".csproj")
                    || lower.ends_with(".fsproj")
                    || lower.ends_with(".vbproj")
                    || lower.ends_with(".sln")
                    || lower.ends_with("global.json")
            })
            .cloned()
            .collect(),
        evidence: vec![".NET project or solution manifest detected".into()],
        suggested_capability: Some("generic-toolchain".into()),
        suggested_checks: vec![
            check(
                "dotnet-build",
                "build",
                "Build the .NET solution or project",
                &["dotnet", "build"],
            ),
            check(
                "dotnet-test",
                "test",
                "Run the .NET test projects",
                &["dotnet", "test"],
            ),
        ],
    }
}

fn java_toolchain(kind: &str, contents: &BTreeMap<String, String>) -> DiscoveredToolchain {
    let (id, label, manifests, checks) = if kind == "maven" {
        (
            "maven",
            "Java (Maven)",
            manifest_paths(contents, &["pom.xml"]),
            vec![
                check(
                    "maven-test",
                    "test",
                    "Run the Maven test phase",
                    &["mvn", "-q", "test"],
                ),
                check(
                    "maven-package",
                    "build",
                    "Package without running tests",
                    &["mvn", "-q", "-DskipTests", "package"],
                ),
            ],
        )
    } else {
        (
            "gradle",
            "JVM (Gradle)",
            manifest_paths(contents, &["build.gradle", "build.gradle.kts"]),
            vec![
                check(
                    "gradle-test",
                    "test",
                    "Run the Gradle test task",
                    &["./gradlew", "test"],
                ),
                check(
                    "gradle-build",
                    "build",
                    "Run the Gradle build task",
                    &["./gradlew", "build"],
                ),
            ],
        )
    };
    DiscoveredToolchain {
        id: id.into(),
        label: label.into(),
        manifests,
        evidence: vec![format!("{label} build manifest detected")],
        suggested_capability: Some("generic-toolchain".into()),
        suggested_checks: checks,
    }
}

fn ruby_toolchain(contents: &BTreeMap<String, String>) -> DiscoveredToolchain {
    let mut checks = Vec::new();
    let mut evidence = vec!["Gemfile detected".into()];
    let gemfile = first_manifest(contents, "Gemfile")
        .cloned()
        .unwrap_or_default();
    if gemfile.to_lowercase().contains("rspec") {
        evidence.push("RSpec dependency detected".into());
        checks.push(check(
            "ruby-rspec",
            "test",
            "Run the RSpec suite",
            &["bundle", "exec", "rspec"],
        ));
    }
    if contents.keys().any(|path| path.ends_with("Rakefile")) {
        evidence.push("Rakefile detected".into());
        checks.push(check(
            "ruby-rake-test",
            "test",
            "Run the default Rake test task",
            &["bundle", "exec", "rake", "test"],
        ));
    }
    DiscoveredToolchain {
        id: "ruby".into(),
        label: "Ruby (Bundler)".into(),
        manifests: manifest_paths(contents, &["Gemfile", "Gemfile.lock"]),
        evidence,
        suggested_capability: Some("generic-toolchain".into()),
        suggested_checks: checks,
    }
}

fn container_toolchain(contents: &BTreeMap<String, String>) -> DiscoveredToolchain {
    DiscoveredToolchain {
        id: "container".into(),
        label: "Container build".into(),
        manifests: manifest_paths(
            contents,
            &[
                "Dockerfile",
                "compose.yaml",
                "compose.yml",
                "docker-compose.yml",
            ],
        ),
        evidence: vec!["container manifest detected; no build authority is inferred".into()],
        suggested_capability: None,
        suggested_checks: Vec::new(),
    }
}

fn browser_manifest_paths(contents: &BTreeMap<String, String>) -> Vec<String> {
    contents
        .keys()
        .filter(|path| {
            let lower = path.to_lowercase();
            lower.contains("playwright.config") || lower.contains("cypress.config")
        })
        .cloned()
        .collect()
}

fn package_browser_dependency(package: serde_json::Value) -> bool {
    let mut names = Vec::new();
    for key in ["dependencies", "devDependencies"] {
        if let Some(values) = package.get(key).and_then(serde_json::Value::as_object) {
            names.extend(values.keys().cloned());
        }
    }
    names.iter().any(|name| {
        matches!(
            name.as_str(),
            "@playwright/test" | "playwright" | "cypress" | "puppeteer"
        )
    })
}

fn browser_checks(contents: &BTreeMap<String, String>) -> Vec<SpecCheck> {
    let has_playwright = contents
        .keys()
        .any(|path| path.to_lowercase().contains("playwright.config"))
        || first_manifest(contents, "package.json")
            .and_then(|value| serde_json::from_str::<serde_json::Value>(value).ok())
            .is_some_and(|package| {
                ["dependencies", "devDependencies"].iter().any(|key| {
                    package
                        .get(key)
                        .and_then(serde_json::Value::as_object)
                        .is_some_and(|values| {
                            values.contains_key("@playwright/test")
                                || values.contains_key("playwright")
                        })
                })
            });
    if has_playwright {
        vec![check(
            "browser-playwright",
            "browser",
            "Run the Playwright browser suite after confirming the worker image",
            &["npx", "--no-install", "playwright", "test"],
        )]
    } else {
        vec![check(
            "browser-cypress",
            "browser",
            "Run the Cypress browser suite after confirming the worker image",
            &["npx", "--no-install", "cypress", "run"],
        )]
    }
}

pub(crate) fn is_commit_id(value: &str) -> bool {
    matches!(value.len(), 40 | 64) && value.bytes().all(|byte| byte.is_ascii_hexdigit())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_clean_https_urls() {
        assert!(validate_url("https://example.com/org/repo.git", false).is_ok());
        assert!(validate_url("http://example.com/org/repo.git", false).is_err());
        assert!(validate_url("http://example.com/org/repo.git", true).is_ok());
    }

    #[test]
    fn rejects_credentials_flags_and_whitespace() {
        for invalid in [
            "https://user:pass@example.com/repo.git",
            "https://user@example.com/repo.git",
            "--upload-pack=evil",
            "https://example.com/repo.git?x=1",
            " https://example.com/repo.git",
            "https://example.com/repo .git",
            "file:///tmp/repo",
        ] {
            assert!(validate_url(invalid, false).is_err(), "{invalid}");
        }
    }

    #[test]
    fn derives_only_github_clone_urls_from_validated_coordinates() {
        assert_eq!(
            github_clone_url("acme", "widgets").unwrap(),
            "https://github.com/acme/widgets.git"
        );
        assert!(github_clone_url("../acme", "widgets").is_err());
        assert!(github_clone_url("acme", "widgets.git").is_err());
        assert!(github_clone_url("acme", "widgets/extra").is_err());
    }

    #[test]
    fn github_clone_command_never_puts_the_token_in_argv() {
        let spec = GitCommandSpec::build(
            "https://github.com/acme/private-widgets.git",
            Path::new("/projects/.import-test"),
            false,
            Some("ghp_test_token_1234567890"),
        );
        assert!(!spec.args.iter().any(|arg| arg.contains("ghp_test")));
        assert!(!spec.args.iter().any(|arg| arg.contains("Authorization")));
        assert_eq!(
            spec.env
                .iter()
                .find(|(key, _)| key == "GIT_CONFIG_KEY_3")
                .map(|(_, value)| value.as_str()),
            Some("http.extraHeader")
        );
        let header = spec
            .env
            .iter()
            .find(|(key, _)| key == "GIT_CONFIG_VALUE_3")
            .map(|(_, value)| value.as_str())
            .unwrap();
        assert!(header.starts_with("Authorization: Basic "));
        assert!(!header.contains("ghp_test_token_1234567890"));
        assert!(
            spec.args
                .iter()
                .any(|arg| arg == "https://github.com/acme/private-widgets.git")
        );
        assert!(
            spec.env.iter().any(|(key, value)| {
                key == "GIT_CONFIG_KEY_0" && value == "http.followRedirects"
            })
        );
        assert!(
            spec.env
                .iter()
                .any(|(key, value)| { key == "GIT_CONFIG_VALUE_0" && value == "false" })
        );
    }

    #[test]
    fn imports_an_uploaded_folder_archive_and_initializes_git() {
        let root = fixture_root("archive-import");
        std::fs::create_dir_all(&root).unwrap();
        let mut buffer = Cursor::new(Vec::new());
        {
            let mut writer = zip::ZipWriter::new(&mut buffer);
            writer
                .start_file("src/lib.rs", zip::write::SimpleFileOptions::default())
                .unwrap();
            writer.write_all(b"pub fn imported() {}\n").unwrap();
            writer.finish().unwrap();
        }
        let bytes = buffer.into_inner();
        let imported = import_archive(&root, "My Project", "archive-test-key", &bytes).unwrap();
        assert!(imported.starts_with(root.canonicalize().unwrap()));
        assert_eq!(
            std::fs::read_to_string(imported.join("src/lib.rs")).unwrap(),
            "pub fn imported() {}\n"
        );
        assert!(imported.join(".git").is_dir());
        let replay = import_archive(&root, "My Project", "archive-test-key", &bytes).unwrap();
        assert_eq!(replay, imported);
        assert_eq!(std::fs::read_dir(&root).unwrap().count(), 1);
        let conflict = import_archive(
            &root,
            "My Project",
            "archive-test-key",
            b"different archive bytes",
        )
        .unwrap_err();
        assert!(
            conflict
                .to_string()
                .contains("reused with different content or name")
        );
        assert_eq!(std::fs::read_dir(&root).unwrap().count(), 1);
        let before = std::fs::read_dir(&root).unwrap().count();
        let error = import_archive(&root, "Broken", "broken-key", b"not a zip").unwrap_err();
        assert!(error.to_string().contains("ZIP archive is invalid"));
        assert_eq!(std::fs::read_dir(&root).unwrap().count(), before);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn rejects_a_managed_root_nested_in_a_parent_git_worktree() {
        let parent = fixture_root("nested-worktree");
        git(&parent, &["init", "-q"]);
        let approved = parent.join("managed");
        std::fs::create_dir_all(&approved).unwrap();
        let requested = approved.join("checkout");
        std::fs::create_dir_all(&requested).unwrap();
        let error = approved_local_repository(Some(&approved), requested.to_str().unwrap())
            .expect_err("a parent worktree outside the approved root must be rejected");
        assert!(
            error
                .to_string()
                .contains("the Git worktree root is outside the managed projects root")
        );
        let _ = std::fs::remove_dir_all(parent);
    }

    #[test]
    fn base64_matches_known_vectors() {
        assert_eq!(base64_standard(b""), "");
        assert_eq!(base64_standard(b"f"), "Zg==");
        assert_eq!(base64_standard(b"fo"), "Zm8=");
        assert_eq!(base64_standard(b"foo"), "Zm9v");
        assert_eq!(base64_standard(b"foobar"), "Zm9vYmFy");
    }

    fn fixture_root(name: &str) -> PathBuf {
        let root = std::env::temp_dir().join(format!(
            "factory-project-import-{name}-{}",
            uuid::Uuid::new_v4()
        ));
        std::fs::create_dir_all(&root).unwrap();
        root
    }

    fn git(repository: &Path, args: &[&str]) -> String {
        let output = std::process::Command::new("git")
            .arg("-C")
            .arg(repository)
            .args(args)
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "git {args:?} failed: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        String::from_utf8_lossy(&output.stdout).trim().to_owned()
    }

    fn repository_fixture(name: &str) -> (PathBuf, String) {
        let root = fixture_root(name);
        let repository = root.join("checkout");
        std::fs::create_dir_all(repository.join("src")).unwrap();
        std::fs::write(
            repository.join("Cargo.toml"),
            "[package]\nname = \"fixture\"\nversion = \"0.1.0\"\n",
        )
        .unwrap();
        std::fs::write(repository.join("src/main.rs"), "fn main() {}\n").unwrap();
        std::fs::write(
            repository.join("package.json"),
            r#"{"name":"fixture","scripts":{"test":"vitest run","lint":"biome check ."}}"#,
        )
        .unwrap();
        git(&repository, &["init", "-q"]);
        git(
            &repository,
            &["config", "user.email", "fixture@example.com"],
        );
        git(&repository, &["config", "user.name", "Fixture"]);
        git(&repository, &["add", "."]);
        git(&repository, &["commit", "-q", "-m", "fixture"]);
        let commit = git(&repository, &["rev-parse", "HEAD"]);
        (root, commit)
    }

    #[test]
    fn local_import_is_confined_to_the_approved_root() {
        let root = fixture_root("root");
        let approved = root.join("approved");
        std::fs::create_dir_all(&approved).unwrap();
        let inside = approved.join("repo");
        std::fs::create_dir_all(&inside).unwrap();
        assert_eq!(
            approved_local_path(Some(&root), inside.to_str().unwrap()).unwrap(),
            inside.canonicalize().unwrap()
        );
        let outside = root.join("outside");
        std::fs::create_dir_all(&outside).unwrap();
        assert!(approved_local_path(Some(&approved), outside.to_str().unwrap()).is_err());
        assert!(approved_local_path(None, inside.to_str().unwrap()).is_err());
        assert!(approved_local_path(Some(&root), "relative/repo").is_err());
    }

    #[cfg(unix)]
    #[test]
    fn local_import_rejects_a_symlink_escape() {
        let root = fixture_root("symlink");
        let approved = root.join("approved");
        let outside = root.join("outside");
        std::fs::create_dir_all(&approved).unwrap();
        std::fs::create_dir_all(&outside).unwrap();
        let link = approved.join("escape");
        std::os::unix::fs::symlink(&outside, &link).unwrap();
        let error = approved_local_path(Some(&approved), link.to_str().unwrap()).unwrap_err();
        assert!(
            error
                .to_string()
                .contains("outside the managed projects root")
        );
    }

    #[test]
    fn discovery_is_bound_to_the_commit_and_maps_existing_capabilities() {
        let (root, commit) = repository_fixture("discover");
        let repository = root.join("checkout");
        let discovery = discover(&repository, &commit).unwrap();
        assert_eq!(discovery.base_commit, commit);
        assert_eq!(discovery.provenance, PROVENANCE);
        assert!(
            discovery
                .toolchains
                .iter()
                .any(|toolchain| toolchain.id == "rust")
        );
        assert!(
            discovery
                .toolchains
                .iter()
                .any(|toolchain| toolchain.id == "node")
        );
        assert!(
            discovery
                .suggested_capabilities
                .contains(&"repository-edit".into())
        );
        assert!(
            discovery
                .suggested_capabilities
                .contains(&"generic-toolchain".into())
        );
        assert!(
            discovery
                .suggested_capabilities
                .contains(&"node-toolchain".into())
        );
        assert!(!discovery.suggested_capabilities.contains(&"browser".into()));
        assert!(discovery.suggested_checks.iter().any(|check| {
            check.id == "rust-test" && check.command == ["cargo", "test", "--all-targets"]
        }));
        assert!(
            discovery
                .suggested_checks
                .iter()
                .any(|check| check.id == "node-lint")
        );
        assert!(
            discovery
                .scanned_manifests
                .iter()
                .any(|manifest| manifest == "Cargo.toml")
        );
        // An uncommitted working-tree manifest is not evidence.
        std::fs::write(repository.join("go.mod"), "module example.com/drift\n").unwrap();
        let repeated = discover(&repository, &commit).unwrap();
        assert!(
            !repeated
                .toolchains
                .iter()
                .any(|toolchain| toolchain.id == "go")
        );
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn unsupported_toolchain_yields_only_repository_evidence() {
        let root = fixture_root("unsupported");
        let repository = root.join("checkout");
        std::fs::create_dir_all(&repository).unwrap();
        std::fs::write(repository.join("README.md"), "no manifest\n").unwrap();
        git(&repository, &["init", "-q"]);
        git(
            &repository,
            &["config", "user.email", "fixture@example.com"],
        );
        git(&repository, &["config", "user.name", "Fixture"]);
        git(&repository, &["add", "."]);
        git(&repository, &["commit", "-q", "-m", "fixture"]);
        let commit = git(&repository, &["rev-parse", "HEAD"]);
        let discovery = discover(&repository, &commit).unwrap();
        assert!(discovery.toolchains.is_empty());
        assert_eq!(
            discovery.suggested_capabilities,
            vec!["repository-edit".to_string()]
        );
        assert!(discovery.suggested_checks.is_empty());
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn discovery_inventory_includes_nested_manifests_from_the_base_commit() {
        let root = fixture_root("nested-inventory");
        let repository = root.join("checkout");
        std::fs::create_dir_all(repository.join("web")).unwrap();
        std::fs::create_dir_all(repository.join("service")).unwrap();
        std::fs::create_dir_all(repository.join("go")).unwrap();
        std::fs::write(
            repository.join("Cargo.toml"),
            "[workspace]\nmembers = [\"crates/app\"]\n[workspace.dependencies]\nserde = \"1.0.210\"\n",
        )
        .unwrap();
        std::fs::write(
            repository.join("web/package.json"),
            r#"{"dependencies":{"react":"18.3.1","vite":"^5.4.0"}}"#,
        )
        .unwrap();
        std::fs::write(
            repository.join("web/pnpm-lock.yaml"),
            "lockfileVersion: '9.0'\n",
        )
        .unwrap();
        std::fs::write(
            repository.join("service/pyproject.toml"),
            "[project]\ndependencies = [\"requests==2.32.3\"]\n",
        )
        .unwrap();
        std::fs::write(
            repository.join("service/uv.lock"),
            "[[package]]\nname=\"requests\"\nversion=\"2.32.3\"\n",
        )
        .unwrap();
        std::fs::write(
            repository.join("go/go.mod"),
            "module example.com/x\n\nrequire github.com/gin-gonic/gin v1.10.0\n",
        )
        .unwrap();
        std::fs::write(repository.join("devenv.nix"), "{ }\n").unwrap();
        git(&repository, &["init", "-q"]);
        git(
            &repository,
            &["config", "user.email", "fixture@example.com"],
        );
        git(&repository, &["config", "user.name", "Fixture"]);
        git(&repository, &["add", "."]);
        git(&repository, &["commit", "-q", "-m", "base"]);
        let base = git(&repository, &["rev-parse", "HEAD"]);
        // An uncommitted manifest is never inventory evidence.
        std::fs::write(
            repository.join("uncommitted/package.json"),
            r#"{"dependencies":{"left-pad":"1.3.0"}}"#,
        )
        .unwrap_or_else(|_| {
            std::fs::create_dir_all(repository.join("uncommitted")).unwrap();
            std::fs::write(
                repository.join("uncommitted/package.json"),
                r#"{"dependencies":{"left-pad":"1.3.0"}}"#,
            )
            .unwrap();
        });
        let discovery = discover(&repository, &base).unwrap();
        let inventory = &discovery.inventory;
        assert!(inventory.adapters.contains(&"cargo".into()));
        assert!(inventory.adapters.contains(&"pnpm".into()));
        assert!(inventory.adapters.contains(&"python-uv".into()));
        assert!(inventory.adapters.contains(&"go".into()));
        assert!(inventory.adapters.contains(&"nix".into()));
        assert!(inventory.libraries.iter().any(|library| {
            library.name == "react"
                && library.adapter == "pnpm"
                && library.manifest == "web/package.json"
                && library.pinned
        }));
        assert!(inventory.libraries.iter().any(|library| {
            library.name == "vite" && library.adapter == "pnpm" && !library.pinned
        }));
        assert!(
            !inventory
                .libraries
                .iter()
                .any(|library| library.name == "left-pad")
        );
        assert!(
            inventory
                .manifest_records
                .iter()
                .all(|record| record.provenance.contains(&base))
        );
        assert_eq!(discovery.scanned_manifests, inventory.manifests);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn suggested_quality_policy_is_discovery_data() {
        let browser = suggested_quality_policy(&[
            "repository-edit".into(),
            "node-toolchain".into(),
            "browser".into(),
        ]);
        assert_eq!(
            browser.required_kinds,
            vec!["format", "test", "functional", "negative", "browser"]
        );
        assert!(browser.required_tags.is_empty());
        let generic = suggested_quality_policy(&["custom-toolchain".into()]);
        assert_eq!(
            generic.required_kinds,
            vec!["build", "test", "functional", "negative"]
        );
    }

    #[test]
    fn discovery_requires_an_exact_commit() {
        let root = fixture_root("commit");
        let error = discover(&root, "HEAD").unwrap_err();
        assert!(error.to_string().contains("exact commit"));
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn sync_fetch_command_keeps_tokens_out_of_argv_and_hardens_git() {
        let spec = GitFetchSpec::build(
            "https://github.com/acme/private-widgets.git",
            "main",
            false,
            Some("ghp_sync_token_1234567890"),
            false,
        );
        assert!(!spec.args.iter().any(|arg| arg.contains("ghp_sync")));
        assert!(spec.args.iter().any(|arg| arg == "fetch"));
        assert!(spec.args.iter().any(|arg| arg == "--no-tags"));
        assert!(
            spec.args
                .iter()
                .any(|arg| arg == "refs/heads/main:refs/factory/sync/main")
        );
        assert!(
            spec.env
                .iter()
                .any(|(key, value)| key == "GIT_ALLOW_PROTOCOL" && value == "https")
        );
        assert!(
            spec.env
                .iter()
                .any(|(key, value)| key == "GIT_TERMINAL_PROMPT" && value == "0")
        );
        assert!(
            spec.env
                .iter()
                .any(|(key, value)| { key == "GIT_CONFIG_KEY_3" && value == "http.extraHeader" })
        );
        let error = redact_git_error(
            b"fatal: Authorization: Basic c2VjcmV0 token=ghp_sync_token_1234567890",
            Some("ghp_sync_token_1234567890"),
        );
        assert!(!error.contains("ghp_sync_token_1234567890"));
        assert!(error.contains("<redacted>"));
    }

    #[tokio::test]
    async fn refresh_fetches_new_commit_without_touching_the_working_tree() {
        let root = fixture_root("remote-refresh");
        let seed = root.join("seed");
        std::fs::create_dir_all(&seed).unwrap();
        std::fs::write(seed.join("README.md"), "base\n").unwrap();
        git(&seed, &["init", "-q"]);
        git(&seed, &["checkout", "-q", "-b", "main"]);
        git(&seed, &["config", "user.email", "fixture@example.com"]);
        git(&seed, &["config", "user.name", "Fixture"]);
        git(&seed, &["add", "."]);
        git(&seed, &["commit", "-q", "-m", "base"]);
        let base = git(&seed, &["rev-parse", "HEAD"]);

        let bare = root.join("remote.git");
        std::fs::create_dir_all(&bare).unwrap();
        git(&bare, &["init", "--bare", "-q"]);
        let bare_path = bare.to_str().unwrap();
        git(&seed, &["remote", "add", "origin", bare_path]);
        git(&seed, &["push", "-q", "origin", "main"]);
        git(&bare, &["symbolic-ref", "HEAD", "refs/heads/main"]);

        let managed = root.join("managed");
        let clone = std::process::Command::new("git")
            .args(["clone", "-q", bare_path, managed.to_str().unwrap()])
            .output()
            .unwrap();
        assert!(
            clone.status.success(),
            "{}",
            String::from_utf8_lossy(&clone.stderr)
        );

        let initial = fetch_remote_ref_impl(&managed, bare_path, "main", false, None, true)
            .await
            .unwrap();
        assert_eq!(initial, base);

        std::fs::write(seed.join("README.md"), "updated\n").unwrap();
        git(&seed, &["add", "."]);
        git(&seed, &["commit", "-q", "-m", "next"]);
        let next = git(&seed, &["rev-parse", "HEAD"]);
        git(&seed, &["push", "-q", "origin", "main"]);

        let head_before = git(&managed, &["rev-parse", "HEAD"]);
        let status_before = git(&managed, &["status", "--porcelain"]);
        let refreshed = fetch_remote_ref_impl(&managed, bare_path, "main", false, None, true)
            .await
            .unwrap();
        assert_eq!(refreshed, next);
        assert_ne!(refreshed, base);
        git(
            &managed,
            &["cat-file", "-e", &format!("{refreshed}^{{commit}}")],
        );
        assert_eq!(git(&managed, &["rev-parse", "HEAD"]), head_before);
        assert_eq!(git(&managed, &["status", "--porcelain"]), status_before);
        assert!(status_before.is_empty());
        assert_eq!(
            std::fs::read_to_string(managed.join("README.md")).unwrap(),
            "base\n"
        );
        assert!(crate::workspace::is_ancestor(&managed, &base, &next).unwrap());
        assert_eq!(
            crate::project_sync::classify_sync(&base, Some(&next), true, false),
            crate::project_sync::ProjectSyncState::Behind
        );

        assert!(matches!(
            refresh_remote_reference(&managed, bare_path, "main", false, None).await,
            Err(ImportError::Invalid(_))
        ));
        assert!(matches!(
            refresh_remote_reference(
                &managed,
                "https://example.com/repo.git",
                "--upload-pack=evil",
                false,
                None,
            )
            .await,
            Err(ImportError::Invalid(_))
        ));

        sync_managed_working_tree(&managed, &next).await.unwrap();
        assert_eq!(git(&managed, &["rev-parse", "HEAD"]), next);
        assert_eq!(
            std::fs::read_to_string(managed.join("README.md")).unwrap(),
            "updated\n"
        );
        assert_eq!(git(&managed, &["status", "--porcelain"]), "");
        assert!(matches!(
            sync_managed_working_tree(&managed, "HEAD").await,
            Err(ImportError::Invalid(_))
        ));
        let _ = std::fs::remove_dir_all(root);
    }
}
