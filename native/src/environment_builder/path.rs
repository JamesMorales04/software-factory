//! Host-path policy for the builder wrapper.
//!
//! Behavior-preserving port of `scripts/environment-builder-path-policy.py`.
//! Every check runs after a `realpath` equivalent and rejects `..` components,
//! so a symlink cannot escape the allowed cache base or project workspace.

use std::env;
use std::ffi::OsString;
use std::fmt;
use std::fs;
use std::path::{Component, Path, PathBuf};

const PROTECTED_COMPONENTS: &[&str] = &[".ssh", ".gnupg", ".config", ".git"];
const PROTECTED_SEQUENCES: &[&str] = &[".local/share/containers", "podman.sock", "docker.sock"];
const EXACT_FORBIDDEN: &[&str] = &[
    "/", "/root", "/home", "/etc", "/proc", "/sys", "/dev", "/run", "/var/run",
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PathPolicyError {
    pub message: String,
}

impl PathPolicyError {
    fn new(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
        }
    }
}

impl fmt::Display for PathPolicyError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.message)
    }
}

impl std::error::Error for PathPolicyError {}

/// Resolve a path like `os.path.realpath(strict=False)`.
///
/// The longest existing prefix is canonicalized (which resolves symlinks) and
/// the non-existing remainder is appended lexically. The caller has already
/// rejected `..`, so the remainder cannot traverse upward.
pub fn realpath(path: &Path) -> Result<PathBuf, PathPolicyError> {
    if path.as_os_str().is_empty() {
        return Err(PathPolicyError::new("an empty path is not allowed"));
    }
    let absolute = if path.is_absolute() {
        path.to_path_buf()
    } else {
        env::current_dir()
            .map_err(|error| {
                PathPolicyError::new(format!("cannot resolve current directory: {error}"))
            })?
            .join(path)
    };
    let mut existing = absolute.clone();
    let mut tail: Vec<OsString> = Vec::new();
    loop {
        match fs::canonicalize(&existing) {
            Ok(mut resolved) => {
                for part in tail.iter().rev() {
                    resolved.push(part);
                }
                return Ok(resolved);
            }
            Err(_) => {
                let Some(name) = existing.file_name().map(|name| name.to_os_string()) else {
                    return Err(PathPolicyError::new(format!(
                        "path {} cannot be resolved",
                        path.display()
                    )));
                };
                tail.push(name);
                if !existing.pop() {
                    return Err(PathPolicyError::new(format!(
                        "path {} cannot be resolved",
                        path.display()
                    )));
                }
            }
        }
    }
}

fn canonical(path: &Path) -> Result<PathBuf, PathPolicyError> {
    if path.as_os_str().is_empty() {
        return Err(PathPolicyError::new("an empty path is not allowed"));
    }
    if path
        .components()
        .any(|component| matches!(component, Component::ParentDir))
    {
        return Err(PathPolicyError::new(format!(
            "path {} contains a '..' component",
            path.display()
        )));
    }
    realpath(path)
}

fn is_under(child: &Path, parent: &Path) -> bool {
    if parent == Path::new("/") {
        return true;
    }
    child == parent || child.starts_with(parent)
}

fn reject_protected(real: &Path) -> Result<(), PathPolicyError> {
    if real.components().any(|component| {
        let name = component.as_os_str();
        PROTECTED_COMPONENTS
            .iter()
            .any(|protected| name == std::ffi::OsStr::new(*protected))
    }) {
        return Err(PathPolicyError::new(format!(
            "path {} contains a protected component",
            real.display()
        )));
    }
    let rendered = real.to_string_lossy();
    if let Some(sequence) = PROTECTED_SEQUENCES
        .iter()
        .find(|sequence| rendered.contains(**sequence))
    {
        return Err(PathPolicyError::new(format!(
            "path {} exposes a protected container/credential location ({sequence})",
            real.display()
        )));
    }
    Ok(())
}

fn is_exactly_forbidden(path: &Path) -> bool {
    EXACT_FORBIDDEN
        .iter()
        .any(|forbidden| path == Path::new(forbidden))
}

pub fn validate_cache_base(
    path: &Path,
    home: &Path,
    root: &Path,
) -> Result<PathBuf, PathPolicyError> {
    let real = canonical(path)?;
    if is_exactly_forbidden(&real) || real == realpath(home)? {
        return Err(PathPolicyError::new(format!(
            "cache base {} is a protected host path",
            real.display()
        )));
    }
    if is_under(&real, &realpath(root)?) {
        return Err(PathPolicyError::new(format!(
            "cache base {} is inside the repository root",
            real.display()
        )));
    }
    reject_protected(&real)?;
    Ok(real)
}

pub fn validate_cache(path: &Path, base: &Path, root: &Path) -> Result<PathBuf, PathPolicyError> {
    let real = canonical(path)?;
    if !is_under(&real, base) {
        return Err(PathPolicyError::new(format!(
            "cache {} is not under the allowed cache base {}",
            real.display(),
            base.display()
        )));
    }
    if is_under(&real, &realpath(root)?) {
        return Err(PathPolicyError::new(format!(
            "cache {} is inside the repository root",
            real.display()
        )));
    }
    reject_protected(&real)?;
    Ok(real)
}

pub fn validate_child(path: &Path, cache: &Path, root: &Path) -> Result<PathBuf, PathPolicyError> {
    let real = canonical(path)?;
    if !is_under(&real, cache) {
        return Err(PathPolicyError::new(format!(
            "path {} is not under the builder cache {}",
            real.display(),
            cache.display()
        )));
    }
    if is_under(&real, &realpath(root)?) {
        return Err(PathPolicyError::new(format!(
            "path {} is inside the repository root",
            real.display()
        )));
    }
    reject_protected(&real)?;
    Ok(real)
}

pub fn validate_workspace(
    path: &Path,
    home: &Path,
    root: &Path,
) -> Result<PathBuf, PathPolicyError> {
    let real = canonical(path)?;
    let home_real = realpath(home)?;
    let root_real = realpath(root)?;
    if is_exactly_forbidden(&real) || real == home_real || real == root_real {
        return Err(PathPolicyError::new(format!(
            "workspace {} is a protected host path",
            real.display()
        )));
    }
    if is_under(&real, &root_real) {
        return Err(PathPolicyError::new(format!(
            "workspace {} is inside the repository root",
            real.display()
        )));
    }
    reject_protected(&real)?;
    if !real.is_dir() {
        return Err(PathPolicyError::new(format!(
            "workspace {} is not a directory",
            real.display()
        )));
    }
    Ok(real)
}

#[cfg(test)]
mod tests {
    use super::*;

    struct TestDir(PathBuf);

    impl TestDir {
        fn new() -> Self {
            let path =
                env::temp_dir().join(format!("factory-builder-path-{}", uuid::Uuid::new_v4()));
            fs::create_dir_all(&path).expect("test directory");
            Self(path)
        }

        fn path(&self) -> &Path {
            &self.0
        }
    }

    impl Drop for TestDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn home_and_root() -> (PathBuf, PathBuf) {
        (
            PathBuf::from(env::var("HOME").unwrap_or_else(|_| "/tmp".into())),
            PathBuf::from(env!("CARGO_MANIFEST_DIR"))
                .parent()
                .expect("workspace root")
                .to_path_buf(),
        )
    }

    #[test]
    fn cache_base_accepts_default_and_rejects_ssh() {
        let (home, root) = home_and_root();
        let base = home.join(".cache/software-factory");
        assert_eq!(
            validate_cache_base(&base, &home, &root).unwrap(),
            realpath(&base).unwrap()
        );
        assert!(validate_cache_base(&home.join(".ssh"), &home, &root).is_err());
        assert!(validate_cache_base(&root.join(".cache"), &home, &root).is_err());
    }

    #[test]
    fn cache_rejects_protected_descendant() {
        let (home, root) = home_and_root();
        let base = home.join(".cache/software-factory");
        assert!(validate_cache(&home.join(".ssh/cache"), &base, &root).is_err());
    }

    #[test]
    fn workspace_rejects_ssh_git_and_root() {
        let (home, root) = home_and_root();
        assert!(validate_workspace(&home.join(".ssh"), &home, &root).is_err());
        assert!(validate_workspace(&root.join(".git"), &home, &root).is_err());
        assert!(validate_workspace(&root, &home, &root).is_err());
    }

    #[test]
    fn workspace_accepts_temp_project() {
        let (home, root) = home_and_root();
        let directory = TestDir::new();
        assert_eq!(
            validate_workspace(directory.path(), &home, &root).unwrap(),
            realpath(directory.path()).unwrap()
        );
    }

    #[test]
    fn child_must_stay_under_cache_and_reject_dotdot() {
        let (_home, root) = home_and_root();
        let directory = TestDir::new();
        let cache = directory.path().join("cache");
        fs::create_dir_all(cache.join("runs/one")).unwrap();
        let inside = cache.join("runs/one");
        assert_eq!(
            validate_child(&inside, &cache, &root).unwrap(),
            realpath(&inside).unwrap()
        );
        assert!(validate_child(&directory.path().join("outside"), &cache, &root).is_err());
        let traversal = PathBuf::from(format!("{}/../outside", cache.display()));
        assert!(validate_child(&traversal, &cache, &root).is_err());
    }

    #[test]
    fn symlink_escape_is_rejected() {
        let (_home, root) = home_and_root();
        let directory = TestDir::new();
        let cache = directory.path().join("cache");
        let outside = directory.path().join("outside");
        fs::create_dir_all(&cache).unwrap();
        fs::create_dir_all(&outside).unwrap();
        std::os::unix::fs::symlink(&outside, cache.join("escape")).unwrap();
        assert!(validate_child(&cache.join("escape"), &cache, &root).is_err());
    }

    #[test]
    fn relative_paths_are_absolutized_before_policy() {
        let result = realpath(Path::new("relative/path"));
        assert!(result.is_ok_and(|path| path.is_absolute()));
    }
}
